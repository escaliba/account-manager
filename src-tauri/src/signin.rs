use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const NAMES: [&str; 2] = ["RobloxCookies.dat", "appStorage.json"];

// every client shares these, so the newest sign-in would replace the others' (error 773 on teleports)
pub struct SignInFiles {
    paths: [PathBuf; 2],
    held: Mutex<[Option<File>; 2]>,
}

impl SignInFiles {
    pub fn new(roblox: &Path) -> Self {
        let folder = roblox.join("LocalStorage");
        Self {
            paths: NAMES.map(|name| folder.join(name)),
            held: Mutex::default(),
        }
    }

    pub fn hold(&self, wanted: bool) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        for (slot, path) in held.iter_mut().zip(&self.paths) {
            if !wanted {
                *slot = None;
            } else if slot.is_none() {
                *slot = File::options().read(true).share_mode(0).open(path).ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn nobody_else_can_open_the_files_while_they_are_held() {
        let roblox = tempfile::tempdir().unwrap();
        let folder = roblox.path().join("LocalStorage");
        fs::create_dir(&folder).unwrap();
        let [cookies, storage] = NAMES.map(|name| folder.join(name));
        fs::write(&cookies, "first").unwrap();

        let files = SignInFiles::new(roblox.path());
        files.hold(true);
        assert!(fs::read(&cookies).is_err());
        assert!(fs::write(&cookies, "second").is_err());
        assert!(!storage.exists());

        fs::write(&storage, "{}").unwrap();
        files.hold(true);
        assert!(fs::read(&storage).is_err());

        files.hold(false);
        assert_eq!(fs::read(&cookies).unwrap(), b"first");
        fs::write(&storage, "changed").unwrap();
    }

    #[test]
    fn a_file_in_use_is_held_as_soon_as_it_is_free() {
        let roblox = tempfile::tempdir().unwrap();
        let folder = roblox.path().join("LocalStorage");
        fs::create_dir(&folder).unwrap();
        let path = folder.join(NAMES[0]);
        fs::write(&path, "first").unwrap();
        let files = SignInFiles::new(roblox.path());
        let busy = File::open(&path).unwrap();
        files.hold(true);
        drop(busy);
        assert!(fs::read(&path).is_ok());
        files.hold(true);
        assert!(fs::read(&path).is_err());
    }
}
