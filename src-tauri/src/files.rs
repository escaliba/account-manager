use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::{
    REPLACEFILE_IGNORE_ACL_ERRORS, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::HSTRING;
use zeroize::Zeroizing;

use crate::dpapi;

type Outcome<T> = std::result::Result<T, String>;

pub enum Found<R> {
    Nothing,
    Good { value: R, restored: bool },
    Broken(String),
}

pub struct Files {
    path: PathBuf,
    days: usize,
}

impl Files {
    pub fn new(path: PathBuf, days: usize) -> Self {
        Self { path, days }
    }

    pub fn read<R>(&self, parse: impl Fn(&[u8]) -> Outcome<R>) -> Found<R> {
        let load = |path: &Path| -> Outcome<Option<R>> {
            match fs::read(path) {
                Ok(sealed) => {
                    let plain = dpapi::unprotect(&sealed).map_err(|error| error.message())?;
                    parse(&Zeroizing::new(plain)).map(Some)
                }
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        };
        let current = load(&self.path);
        if let Ok(Some(value)) = current {
            return Found::Good {
                value,
                restored: false,
            };
        }
        for copy in self.copies() {
            if let Ok(Some(value)) = load(&copy) {
                let _ = fs::rename(&self.path, self.broken());
                let _ = fs::copy(&copy, &self.path);
                return Found::Good {
                    value,
                    restored: true,
                };
            }
        }
        match current {
            Err(reason) => Found::Broken(reason),
            _ => Found::Nothing,
        }
    }

    pub fn write(&self, plain: &[u8]) -> Outcome<()> {
        let sealed = dpapi::protect(plain).map_err(|error| error.message())?;
        self.replace(&sealed).map_err(|error| error.to_string())
    }

    fn replace(&self, sealed: &[u8]) -> std::io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let staged = self.path.with_extension("tmp");
        let mut file = fs::File::create(&staged)?;
        file.write_all(sealed)?;
        file.sync_all()?;
        drop(file);
        if fs::read(&staged)? != sealed {
            return Err(std::io::Error::other("the disk returned different data"));
        }
        if self.days == 0 || !self.path.exists() {
            return fs::rename(&staged, &self.path);
        }
        fs::create_dir_all(self.folder())?;
        self.keep_today();
        let swapped = unsafe {
            ReplaceFileW(
                &HSTRING::from(self.path.as_path()),
                &HSTRING::from(staged.as_path()),
                &HSTRING::from(self.last().as_path()),
                REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS,
                None,
                None,
            )
        };
        match swapped {
            Ok(()) => Ok(()),
            Err(_) => fs::rename(&staged, &self.path),
        }
    }

    pub fn forget_copies(&self) {
        for copy in self.copies() {
            let _ = fs::remove_file(copy);
        }
        let _ = fs::remove_file(self.broken());
        let _ = fs::copy(&self.path, self.last());
    }

    fn last(&self) -> PathBuf {
        self.folder().join(format!("{}.bak", self.stem()))
    }

    fn broken(&self) -> PathBuf {
        self.folder().join(format!("{}.broken", self.stem()))
    }

    fn folder(&self) -> PathBuf {
        self.path.with_file_name("backups")
    }

    fn copies(&self) -> Vec<PathBuf> {
        let mut copies = vec![self.last()];
        copies.extend(self.daily().into_iter().rev());
        copies
    }

    fn daily(&self) -> Vec<PathBuf> {
        let prefix = format!("{}-", self.stem());
        let mut daily: Vec<PathBuf> = fs::read_dir(self.folder())
            .into_iter()
            .flatten()
            .filter_map(|entry| Some(entry.ok()?.path()))
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(&prefix) && name.ends_with(".dat"))
            })
            .collect();
        daily.sort();
        daily
    }

    fn keep_today(&self) {
        let copy = self.dated("");
        if copy.exists() {
            return;
        }
        let staged = copy.with_extension("tmp");
        let kept = fs::copy(&self.path, &staged).and_then(|_| fs::rename(&staged, &copy));
        let daily = self.daily();
        if kept.is_ok() && daily.len() > self.days {
            for old in &daily[..daily.len() - self.days] {
                let _ = fs::remove_file(old);
            }
        }
    }

    // sorts after the copy of that day, which is older
    pub fn keep_before_update(&self, version: &str) -> std::io::Result<()> {
        let current = match fs::read(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            current => current?,
        };
        fs::create_dir_all(self.folder())?;
        let copy = self.dated(&format!("_{version}"));
        fs::write(&copy, &current)?;
        match fs::read(&copy)? == current {
            true => Ok(()),
            false => Err(std::io::Error::other("the disk returned different data")),
        }
    }

    fn dated(&self, mark: &str) -> PathBuf {
        let now = unsafe { GetLocalTime() };
        let day = format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay);
        let name = format!("{}-{day}{mark}.dat", self.stem());
        self.folder().join(name)
    }

    fn stem(&self) -> String {
        let stem = self.path.file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(plain: &[u8]) -> Outcome<String> {
        let text = String::from_utf8(plain.to_vec()).map_err(|it| it.to_string())?;
        match text.starts_with("ok") {
            true => Ok(text),
            false => Err("nonsense".into()),
        }
    }

    fn save(files: &Files, value: &str) {
        files.write(value.as_bytes()).unwrap();
    }

    fn read(files: &Files) -> (String, bool) {
        match files.read(text) {
            Found::Good { value, restored } => (value, restored),
            Found::Nothing => ("nothing".into(), false),
            Found::Broken(reason) => (reason, false),
        }
    }

    #[test]
    fn a_damaged_file_comes_back_from_the_copy() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        let files = Files::new(path.clone(), 7);
        assert_eq!(read(&files), ("nothing".into(), false));
        save(&files, "ok 1");
        save(&files, "ok 2");
        assert_eq!(read(&files), ("ok 2".into(), false));

        for damage in [&b""[..], b"half a file", &[0; 4096]] {
            fs::write(&path, damage).unwrap();
            assert_eq!(read(&files), ("ok 1".into(), true));
            assert_eq!(read(&files), ("ok 1".into(), false));
        }
        fs::write(&path, dpapi::protect(b"valid but wrong").unwrap()).unwrap();
        assert_eq!(read(&files), ("ok 1".into(), true));
        fs::remove_file(&path).unwrap();
        assert_eq!(read(&files), ("ok 1".into(), true));
    }

    #[test]
    fn a_leftover_half_written_file_is_ignored() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        let files = Files::new(path.clone(), 7);
        save(&files, "ok 1");
        fs::write(path.with_extension("tmp"), b"power cut").unwrap();
        assert_eq!(read(&files), ("ok 1".into(), false));
        save(&files, "ok 2");
        assert_eq!(read(&files), ("ok 2".into(), false));
    }

    #[test]
    fn falls_back_to_a_daily_copy_and_keeps_only_a_week() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.dat");
        let files = Files::new(path.clone(), 7);
        fs::create_dir_all(files.folder()).unwrap();
        for day in 10..20 {
            let name = format!("accounts-2020-01-{day}.dat");
            let old = dpapi::protect(format!("ok {day}").as_bytes()).unwrap();
            fs::write(files.folder().join(name), old).unwrap();
        }
        save(&files, "ok a");
        save(&files, "ok b");
        assert_eq!(files.daily().len(), 7);
        fs::write(&path, b"x").unwrap();
        fs::write(files.last(), b"x").unwrap();
        assert_eq!(read(&files), ("ok a".into(), true));
        fs::write(&path, b"x").unwrap();
        fs::remove_file(files.daily().last().unwrap()).unwrap();
        assert_eq!(read(&files), ("ok 19".into(), true));
    }

    #[test]
    fn forgetting_copies_leaves_only_the_current_data() {
        let folder = tempfile::tempdir().unwrap();
        let files = Files::new(folder.path().join("accounts.dat"), 7);
        save(&files, "ok old");
        save(&files, "ok new");
        files.forget_copies();
        assert!(files.daily().is_empty());
        let (new, last) = (fs::read(&files.path), fs::read(files.last()));
        assert_eq!(new.unwrap(), last.unwrap());
    }

    #[test]
    fn an_update_keeps_a_copy_that_a_new_password_removes() {
        let folder = tempfile::tempdir().unwrap();
        let files = Files::new(folder.path().join("accounts.dat"), 7);
        files.keep_before_update("0.13.0").unwrap();
        assert!(files.copies().iter().all(|it| !it.exists()));
        files.write(b"first").unwrap();
        files.write(b"second").unwrap();
        files.keep_before_update("0.13.0").unwrap();
        let newest = files.daily().pop().unwrap();
        assert!(newest.to_string_lossy().ends_with("_0.13.0.dat"));
        assert_eq!(fs::read(&newest).unwrap(), fs::read(&files.path).unwrap());
        files.forget_copies();
        assert!(!newest.exists());
    }
}
