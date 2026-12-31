use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::files::{Files, Found};

type Outcome<T> = std::result::Result<T, String>;

pub trait Stored: Clone + Default {
    fn read(plain: &[u8]) -> Outcome<Self>;
    fn write(&self) -> Outcome<Zeroizing<Vec<u8>>>;
}

impl<T: Clone + Default + Serialize + DeserializeOwned> Stored for T {
    fn read(plain: &[u8]) -> Outcome<Self> {
        serde_json::from_slice(plain).map_err(|error| error.to_string())
    }

    fn write(&self) -> Outcome<Zeroizing<Vec<u8>>> {
        let plain = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        Ok(Zeroizing::new(plain))
    }
}

pub struct Vault<T> {
    files: Files,
    value: Mutex<Outcome<T>>,
    restored: bool,
}

impl<T: Stored> Vault<T> {
    pub fn open(path: PathBuf, days_kept: usize) -> Self {
        let files = Files::new(path, days_kept);
        let (value, restored) = match files.read(T::read) {
            Found::Good { value, restored } => (Ok(value), restored),
            // without copies it's only a cache, which can start over
            Found::Broken(_) if days_kept == 0 => (Ok(T::default()), false),
            Found::Broken(reason) => (Err(reason), false),
            Found::Nothing => (Ok(T::default()), false),
        };
        Self {
            files,
            value: Mutex::new(value),
            restored,
        }
    }

    pub fn restored(&self) -> bool {
        self.restored
    }

    pub fn get(&self) -> Result<T> {
        self.look(T::clone)
    }

    pub fn look<R>(&self, look: impl FnOnce(&T) -> R) -> Result<R> {
        match &*self.value() {
            Ok(value) => Ok(look(value)),
            Err(reason) => Err(Error::StoreUnreadable(reason.clone())),
        }
    }

    pub fn change<R>(&self, edit: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        self.replace(edit, |next| {
            let plain = next.write().map_err(Error::StoreWrite)?;
            self.files.write(&plain).map_err(Error::StoreWrite)
        })
    }

    pub fn edit<R>(&self, edit: impl FnOnce(&mut T) -> R) -> Result<R> {
        self.change(|value| Ok(edit(value)))
    }

    pub fn change_unsaved<R>(&self, edit: impl FnOnce(&mut T) -> Result<R>) -> Result<R> {
        self.replace(edit, |_| Ok(()))
    }

    pub fn forget_copies(&self) {
        self.files.forget_copies();
    }

    pub fn keep_before_update(&self, version: &str) -> Result<()> {
        // nothing can be saved in the middle of the copy
        let _still = self.value();
        let kept = self.files.keep_before_update(version);
        kept.map_err(|error| Error::StoreWrite(error.to_string()))
    }

    fn replace<R>(
        &self,
        edit: impl FnOnce(&mut T) -> Result<R>,
        save: impl FnOnce(&T) -> Result<()>,
    ) -> Result<R> {
        match &mut *self.value() {
            Ok(value) => {
                let mut next = value.clone();
                let outcome = edit(&mut next)?;
                save(&next)?;
                *value = next;
                Ok(outcome)
            }
            Err(reason) => Err(Error::StoreUnreadable(reason.clone())),
        }
    }

    fn value(&self) -> MutexGuard<'_, Outcome<T>> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }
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
        assert!(vault.edit(|value| value.push(1)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"from another windows install");
    }

    #[test]
    fn a_cache_keeps_no_copies_and_starts_over_when_broken() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pictures.dat");
        for value in 1..4 {
            Numbers::open(path.clone(), 0)
                .edit(|it| it.push(value))
                .unwrap();
        }
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        assert_eq!(Numbers::open(path.clone(), 0).get().unwrap(), [1, 2, 3]);
        fs::write(&path, b"broken").unwrap();
        let again = Numbers::open(path, 0);
        assert!(again.get().unwrap().is_empty());
        again.edit(|it| it.push(1)).unwrap();
    }

    #[test]
    fn a_refused_change_leaves_everything_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        let vault = Numbers::open(path.clone(), 7);
        vault.edit(|value| value.push(1)).unwrap();
        let refused: Result<()> = vault.change(|value| {
            value.push(2);
            Err(Error::Locked)
        });
        assert!(matches!(refused, Err(Error::Locked)));
        assert_eq!(vault.get().unwrap(), [1]);
        assert_eq!(Numbers::open(path, 7).get().unwrap(), [1]);
    }
}
