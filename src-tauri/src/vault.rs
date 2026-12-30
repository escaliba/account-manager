use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::files::{Files, Found};
use crate::seal::{self, Content, Key};

const SHORTEST_PASSWORD: usize = 8;

enum State<T> {
    Open { value: T, key: Option<Key> },
    Locked(Vec<u8>),
    Unreadable(String),
}

pub struct Vault<T> {
    files: Files,
    state: Mutex<State<T>>,
    restored: bool,
}

impl<T: Clone + Default + Serialize + DeserializeOwned> Vault<T> {
    pub fn open(path: PathBuf, days_kept: usize) -> Self {
        let files = Files::new(path, days_kept);
        let found = files.read(|content| match content {
            Content::Locked(envelope) => Ok(State::Locked(envelope)),
            Content::Plain(plain) => Ok(State::Open {
                value: parse(&plain)?,
                key: None,
            }),
        });
        let (state, restored) = match found {
            Found::Good { value, restored } => (value, restored),
            Found::Broken(reason) => (State::Unreadable(reason), false),
            Found::Nothing => {
                let value = T::default();
                (State::Open { value, key: None }, false)
            }
        };
        Self {
            files,
            state: Mutex::new(state),
            restored,
        }
    }

    pub fn restored(&self) -> bool {
        self.restored
    }

    pub fn is_locked(&self) -> bool {
        matches!(*self.state(), State::Locked(_))
    }

    pub fn has_password(&self) -> bool {
        matches!(
            *self.state(),
            State::Locked(_) | State::Open { key: Some(_), .. }
        )
    }

    pub fn get(&self) -> Result<T> {
        match &*self.state() {
            State::Open { value, .. } => Ok(value.clone()),
            State::Locked(_) => Err(Error::Locked),
            State::Unreadable(reason) => Err(Error::StoreUnreadable(reason.clone())),
        }
    }

    pub fn change<R>(&self, edit: impl FnOnce(&mut T) -> R) -> Result<R> {
        match &mut *self.state() {
            State::Open { value, key } => {
                let mut next = value.clone();
                let outcome = edit(&mut next);
                self.save(&next, key.as_ref())?;
                *value = next;
                Ok(outcome)
            }
            State::Locked(_) => Err(Error::Locked),
            State::Unreadable(reason) => Err(Error::StoreUnreadable(reason.clone())),
        }
    }

    pub fn unlock(&self, password: &str) -> Result<()> {
        let mut state = self.state();
        let State::Locked(envelope) = &*state else {
            return Ok(());
        };
        let (plain, key) = seal::unlock(envelope, password).ok_or(Error::WrongPassword)?;
        *state = State::Open {
            value: parse(&plain).map_err(Error::StoreUnreadable)?,
            key: Some(key),
        };
        Ok(())
    }

    pub fn lock(&self) -> Result<()> {
        let mut state = self.state();
        if let State::Open {
            value,
            key: Some(key),
        } = &*state
        {
            let sealed = pack(value, Some(key))?;
            if let Ok(Content::Locked(envelope)) = seal::open(&sealed) {
                *state = State::Locked(envelope);
            }
        }
        Ok(())
    }

    pub fn set_password(&self, current: &str, new: Option<&str>) -> Result<()> {
        if new.is_some_and(|new| new.chars().count() < SHORTEST_PASSWORD) {
            return Err(Error::BadSetting("Password needs 8 or more letters"));
        }
        let mut state = self.state();
        let State::Open { value, key } = &mut *state else {
            return Err(Error::Locked);
        };
        if let Some(key) = key.as_ref() {
            let sealed = seal::seal(b"", Some(key)).map_err(Error::StoreWrite)?;
            let matches = match seal::open(&sealed) {
                Ok(Content::Locked(envelope)) => seal::unlock(&envelope, current).is_some(),
                _ => false,
            };
            if !matches {
                return Err(Error::WrongPassword);
            }
        }
        let next = new.map(Key::new).transpose().map_err(Error::StoreWrite)?;
        self.save(value, next.as_ref())?;
        // older copies would still open without the new password
        self.files.forget_copies();
        *key = next;
        Ok(())
    }

    fn save(&self, value: &T, key: Option<&Key>) -> Result<()> {
        self.files
            .write(&pack(value, key)?)
            .map_err(Error::StoreWrite)
    }

    fn state(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn pack<T: Serialize>(value: &T, key: Option<&Key>) -> Result<Vec<u8>> {
    let plain = serde_json::to_vec(value).map_err(|error| Error::StoreWrite(error.to_string()))?;
    seal::seal(&Zeroizing::new(plain), key).map_err(Error::StoreWrite)
}

fn parse<T: DeserializeOwned>(plain: &[u8]) -> std::result::Result<T, String> {
    serde_json::from_slice(plain).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    type Numbers = Vault<Vec<u8>>;

    #[test]
    fn never_overwrites_a_file_it_cannot_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        fs::write(&path, b"from another windows install").unwrap();
        let vault = Numbers::open(path.clone(), 7);
        assert!(matches!(vault.get(), Err(Error::StoreUnreadable(_))));
        assert!(vault.change(|value| value.push(1)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"from another windows install");
    }

    #[test]
    fn a_password_locks_every_copy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        let vault = Numbers::open(path.clone(), 7);
        vault.change(|value| value.push(1)).unwrap();
        vault.change(|value| value.push(2)).unwrap();
        assert!(vault.set_password("", Some("short")).is_err());
        vault.set_password("", Some("long enough")).unwrap();
        vault.change(|value| value.push(3)).unwrap();

        let mut files: Vec<_> = fs::read_dir(folder.path()).unwrap().collect();
        files.extend(fs::read_dir(folder.path().join("backups")).unwrap());
        let mut checked = 0;
        for file in files {
            let file = file.unwrap().path();
            if file.is_file() {
                let content = seal::open(&fs::read(&file).unwrap()).unwrap();
                assert!(matches!(content, Content::Locked(_)), "{file:?}");
                checked += 1;
            }
        }
        assert!(checked >= 2);

        let again = Numbers::open(path, 7);
        assert!(again.is_locked() && again.has_password());
        assert!(matches!(again.get(), Err(Error::Locked)));
        assert!(matches!(again.change(|_| ()), Err(Error::Locked)));
        assert!(matches!(
            again.unlock("wrong one"),
            Err(Error::WrongPassword)
        ));
        again.unlock("long enough").unwrap();
        assert_eq!(again.get().unwrap(), [1, 2, 3]);
        again.lock().unwrap();
        assert!(again.is_locked());
        again.unlock("long enough").unwrap();
        assert_eq!(again.get().unwrap(), [1, 2, 3]);
    }

    #[test]
    fn changing_or_removing_the_password_needs_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        let vault = Numbers::open(path.clone(), 7);
        vault.set_password("", Some("first password")).unwrap();
        assert!(matches!(
            vault.set_password("nope", None),
            Err(Error::WrongPassword)
        ));
        vault
            .set_password("first password", Some("second password"))
            .unwrap();
        assert!(
            Numbers::open(path.clone(), 7)
                .unlock("first password")
                .is_err()
        );
        vault.set_password("second password", None).unwrap();
        assert!(!Numbers::open(path, 7).has_password());
    }
}
