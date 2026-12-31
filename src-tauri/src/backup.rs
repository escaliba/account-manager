use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use rfd::FileDialog;
use serde::{Deserialize, Serialize};
use tauri::{Manager, Runtime, WebviewWindow};
use windows::Win32::System::SystemInformation::GetLocalTime;
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::inside::Layout;
use crate::journal;
use crate::prefs::{Prefs, Saved};
use crate::seal::{self, Key};
use crate::store::{Account, Store};

const MARK: &[u8] = b"AMBACKUP1\0";
const LARGEST: u64 = 64 * 1024 * 1024;
const SHORTEST_PASSWORD: usize = 8;
const KIND: &str = "ambackup";

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub accounts: Vec<Account>,
    pub locked_groups: Vec<String>,
    pub layout: Layout,
    pub saved: Saved,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Restored {
    pub added: usize,
    pub known: usize,
    pub unlocked: Vec<String>,
}

#[derive(Default)]
pub struct Picked(Mutex<Option<PathBuf>>);

fn seal(contents: &Contents, password: &str) -> Result<Vec<u8>> {
    if password.chars().count() < SHORTEST_PASSWORD {
        return Err(Error::BadSetting("Password needs 8 or more letters"));
    }
    let plain = serde_json::to_vec(contents).map_err(|it| Error::StoreWrite(it.to_string()))?;
    let plain = Zeroizing::new(plain);
    let key = Key::new(password).map_err(Error::StoreWrite)?;
    let envelope = seal::lock(&plain, &key).map_err(Error::StoreWrite)?;
    Ok([MARK, &envelope].concat())
}

fn open(file: &[u8], password: &str) -> Result<Contents> {
    let envelope = file.strip_prefix(MARK).ok_or(Error::NotBackup)?;
    let key = Key::of(envelope, password).ok_or(Error::NotBackup)?;
    let plain = seal::unlock(envelope, &key).ok_or(Error::WrongPassword)?;
    serde_json::from_slice(&plain).map_err(|_| Error::NotBackup)
}

fn read(path: &Path) -> Result<Vec<u8>> {
    let unreadable = |error: std::io::Error| Error::BackupUnreadable(error.to_string());
    if fs::metadata(path).map_err(unreadable)?.len() > LARGEST {
        return Err(Error::NotBackup);
    }
    let file = fs::read(path).map_err(unreadable)?;
    match file.starts_with(MARK) {
        true => Ok(file),
        false => Err(Error::NotBackup),
    }
}

fn write(path: &Path, file: &[u8]) -> std::io::Result<()> {
    let mut staged = path.as_os_str().to_owned();
    staged.push(".tmp");
    fs::write(&staged, file)?;
    if fs::read(&staged)? != file {
        return Err(std::io::Error::other("the disk returned different data"));
    }
    fs::rename(&staged, path)
}

pub fn save_to(path: &Path, store: &Store, prefs: &Prefs, password: &str) -> Result<usize> {
    let contents = Contents {
        saved: prefs.get()?,
        ..store.everything()?
    };
    let file = seal(&contents, password)?;
    write(path, &file).map_err(|error| Error::StoreWrite(error.to_string()))?;
    Ok(contents.accounts.len())
}

pub fn restore_from(path: &Path, store: &Store, prefs: &Prefs, password: &str) -> Result<Restored> {
    let contents = open(&read(path)?, password)?;
    let is_new = store.everything()?.accounts.is_empty();
    let saved = contents.saved.clone();
    let restored = store.bring_in(contents)?;
    prefs.bring_in(saved, is_new)?;
    Ok(restored)
}

pub fn save<R: Runtime>(window: &WebviewWindow<R>, password: &str) -> Result<Option<usize>> {
    let (store, prefs) = (window.state::<Store>(), window.state::<Prefs>());
    store.everything()?;
    let Some(path) = ask_where(window) else {
        return Ok(None);
    };
    let count = save_to(&path, &store, &prefs, password)?;
    journal::note(format!("Backup saved with {count} accounts"));
    Ok(Some(count))
}

pub fn pick<R: Runtime>(window: &WebviewWindow<R>) -> Result<Option<String>> {
    let Some(path) = ask_which(window) else {
        return Ok(None);
    };
    read(&path)?;
    let name = path.file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let picked = window.state::<Picked>();
    *picked.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(path);
    Ok(Some(name))
}

pub fn restore<R: Runtime>(window: &WebviewWindow<R>, password: &str) -> Result<Restored> {
    let picked = window.state::<Picked>();
    let path = picked.0.lock().unwrap_or_else(PoisonError::into_inner);
    let path = path.clone().ok_or(Error::NotBackup)?;
    let (store, prefs) = (window.state::<Store>(), window.state::<Prefs>());
    let restored = restore_from(&path, &store, &prefs, password)?;
    journal::note(format!(
        "Backup restored, {} accounts added",
        restored.added
    ));
    Ok(restored)
}

#[cfg(debug_assertions)]
fn check_file() -> Option<PathBuf> {
    std::env::var_os("CHECK_BACKUP_FILE").map(PathBuf::from)
}

#[cfg(not(debug_assertions))]
fn check_file() -> Option<PathBuf> {
    None
}

fn dialog<R: Runtime>(window: &WebviewWindow<R>) -> FileDialog {
    FileDialog::new()
        .set_parent(window)
        .add_filter("Escaliba Account Manager backup", &[KIND])
}

fn ask_where<R: Runtime>(window: &WebviewWindow<R>) -> Option<PathBuf> {
    let now = unsafe { GetLocalTime() };
    let day = format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay);
    let name = format!("Accounts {day}.{KIND}");
    check_file().or_else(|| dialog(window).set_file_name(name).save_file())
}

fn ask_which<R: Runtime>(window: &WebviewWindow<R>) -> Option<PathBuf> {
    check_file().or_else(|| dialog(window).pick_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inside::Part;
    use crate::roblox::User;

    const PASSWORD: &str = "only for the file";

    struct Pc {
        store: Store,
        prefs: Prefs,
        _folder: tempfile::TempDir,
    }

    fn pc(ids: &[u64]) -> Pc {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().join("accounts.dat"));
        for id in ids {
            let user = User {
                id: *id,
                name: format!("user{id}"),
                display_name: String::new(),
            };
            let password = Some(format!("secret-{id}"));
            store
                .log_in(user, format!("cookie-{id}"), password)
                .unwrap();
        }
        Pc {
            store,
            prefs: Prefs::open(folder.path().join("settings.dat")),
            _folder: folder,
        }
    }

    #[test]
    fn moves_everything_to_a_new_pc() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("mine.ambackup");
        let old = pc(&[1, 2, 3]);
        old.store.move_to(&[2, 3], "Mains", None).unwrap();
        old.store.edit(2, |it| it.alias = "second".into()).unwrap();
        old.prefs.add_favorite("1818").unwrap();
        let mut settings = old.prefs.settings();
        settings.fps = 77;
        old.prefs.save_settings(settings).unwrap();
        assert_eq!(save_to(&file, &old.store, &old.prefs, PASSWORD).unwrap(), 3);

        let new = pc(&[]);
        let restored = restore_from(&file, &new.store, &new.prefs, PASSWORD).unwrap();
        assert_eq!((restored.added, restored.known), (3, 0));
        let second = new.store.get(2).unwrap();
        assert_eq!(second.cookie, "cookie-2");
        assert_eq!(second.password, "secret-2");
        assert_eq!((second.alias.as_str(), second.group()), ("second", "Mains"));
        assert_eq!(new.prefs.settings().fps, 77);
        assert_eq!(new.prefs.get().unwrap().favorites.len(), 1);
    }

    #[test]
    fn leaves_what_is_already_there_alone() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("mine.ambackup");
        let old = pc(&[1, 2]);
        save_to(&file, &old.store, &old.prefs, PASSWORD).unwrap();
        let new = pc(&[]);
        let user = User {
            id: 1,
            name: "user1".into(),
            display_name: String::new(),
        };
        new.store.log_in(user, "newer-cookie".into(), None).unwrap();
        let mut settings = new.prefs.settings();
        settings.fps = 144;
        new.prefs.save_settings(settings).unwrap();
        for expected in [(1, 1), (0, 2)] {
            let restored = restore_from(&file, &new.store, &new.prefs, PASSWORD).unwrap();
            assert_eq!((restored.added, restored.known), expected);
        }
        assert_eq!(new.store.get(1).unwrap().cookie, "newer-cookie");
        assert_eq!(new.prefs.settings().fps, 144);
    }

    #[test]
    fn locked_groups_need_unlocking_and_are_mentioned_when_they_open_up() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("mine.ambackup");
        let old = pc(&[1, 2]);
        old.store.move_to(&[2], "Mains", None).unwrap();
        old.store
            .set_password("", Some("long enough"), false)
            .unwrap();
        old.store.lock_group("Mains", true).unwrap();
        old.store.lock(Part::Groups).unwrap();
        let refused = save_to(&file, &old.store, &old.prefs, PASSWORD);
        assert!(matches!(refused, Err(Error::Locked)) && !file.exists());
        old.store.unlock("long enough").unwrap();
        save_to(&file, &old.store, &old.prefs, PASSWORD).unwrap();

        let open = pc(&[]);
        let restored = restore_from(&file, &open.store, &open.prefs, PASSWORD).unwrap();
        assert_eq!(restored.unlocked, ["Mains"]);

        let guarded = pc(&[9]);
        guarded
            .store
            .set_password("", Some("another one"), false)
            .unwrap();
        let restored = restore_from(&file, &guarded.store, &guarded.prefs, PASSWORD).unwrap();
        assert!(restored.unlocked.is_empty());
        assert_eq!(guarded.store.ids_in(Part::Groups), [2]);
    }

    #[test]
    fn only_the_right_password_opens_a_real_backup() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("mine.ambackup");
        let pc = pc(&[1]);
        assert!(save_to(&file, &pc.store, &pc.prefs, "short").is_err());
        save_to(&file, &pc.store, &pc.prefs, PASSWORD).unwrap();
        let mut sealed = fs::read(&file).unwrap();
        assert!(!sealed.windows(6).any(|part| part == b"cookie"));
        let with = |password| restore_from(&file, &pc.store, &pc.prefs, password);
        assert!(matches!(with("not this one"), Err(Error::WrongPassword)));
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        fs::write(&file, &sealed).unwrap();
        assert!(matches!(with(PASSWORD), Err(Error::WrongPassword)));
        for other in [&b"just text"[..], MARK, b""] {
            fs::write(&file, other).unwrap();
            assert!(matches!(with(PASSWORD), Err(Error::NotBackup)));
        }
    }
}
