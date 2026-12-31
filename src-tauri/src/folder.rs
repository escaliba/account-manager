use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Error, Result};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::w;

const NAME: &str = "AccountManager";
const OLD_NAME: &str = "local.accountmanager.desktop";
const PAGE_MEMORY: &str = "EBWebView/Default/Local Storage";
const TRIES: usize = 10;
const PAUSE: Duration = Duration::from_millis(200);

pub struct Claim(#[allow(dead_code)] File);

pub fn claim(folder: &Path) -> Result<Claim> {
    fs::create_dir_all(folder)?;
    // a copy started as admin isn't seen by the single instance lock, but it can't share this file
    let file = persist(|| {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
            .open(folder.join("open"))
    })?;
    Ok(Claim(file))
}

pub fn take_over(folder: &Path) -> Result<()> {
    // a check build has a folder of its own and must leave the real one alone
    if folder.file_name().is_none_or(|name| name != NAME) {
        return Ok(());
    }
    let old = folder.with_file_name(OLD_NAME);
    if !old.is_dir() {
        return Ok(());
    }
    if older_is_open() {
        return Err(Error::other("an older version is still open"));
    }
    move_in(&old, folder)
}

fn older_is_open() -> bool {
    let name = w!("local.accountmanager.desktop-sim");
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, name) } {
        Ok(lock) => {
            let _ = unsafe { CloseHandle(lock) };
            true
        }
        Err(_) => false,
    }
}

fn move_in(old: &Path, new: &Path) -> Result<()> {
    fs::create_dir_all(new.join("backups"))?;
    let mut moves: Vec<(OsString, OsString)> = Vec::new();
    for copy in fs::read_dir(old.join("backups")).into_iter().flatten() {
        let name = Path::new("backups").join(copy?.file_name());
        moves.push((name.clone().into(), name.into()));
    }
    // accounts go last, so a move that was cut off carries on at the next start
    for (from, to) in [
        ("settings.bak", "backups/settings.bak"),
        ("accounts.bak", "backups/accounts.bak"),
        ("pictures.dat", "pictures.dat"),
        ("settings.dat", "settings.dat"),
        ("accounts.dat", "accounts.dat"),
    ] {
        moves.push((from.into(), to.into()));
    }
    for (from, to) in moves {
        let (from, to) = (old.join(from), new.join(to));
        if from.exists() && !to.exists() {
            persist(|| fs::rename(&from, &to))?;
        }
    }

    let memory = new.join(PAGE_MEMORY);
    if let Some(parent) = memory.parent()
        && !memory.exists()
    {
        fs::create_dir_all(parent)?;
        let _ = fs::rename(old.join(PAGE_MEMORY), memory);
    }
    let _ = fs::remove_file(old.join("pictures.bak"));
    for rest in ["EBWebView", "browsers"] {
        let _ = fs::remove_dir_all(old.join(rest));
    }
    // these only go when nothing is left inside
    let _ = fs::remove_dir(old.join("backups"));
    let _ = fs::remove_dir(old);
    Ok(())
}

fn persist<T>(mut work: impl FnMut() -> Result<T>) -> Result<T> {
    let mut last = Error::other("not tried");
    for _ in 0..TRIES {
        match work() {
            Ok(done) => return Ok(done),
            Err(error) => last = error,
        }
        sleep(PAUSE);
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    const FILES: [&str; 8] = [
        "accounts.dat",
        "accounts.bak",
        "settings.dat",
        "settings.bak",
        "pictures.dat",
        "pictures.bak",
        "backups/accounts-2026-12-30.dat",
        "EBWebView/Default/Local Storage/leveldb/000003.log",
    ];

    fn fill(folder: &Path, files: &[&str]) {
        for name in files
            .iter()
            .chain(&["EBWebView/Default/Cache/big", "browsers/1/x"])
        {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, name).unwrap();
        }
    }

    fn files(folder: &Path) -> BTreeMap<String, String> {
        let mut found = BTreeMap::new();
        let mut open: Vec<PathBuf> = vec![folder.into()];
        while let Some(next) = open.pop() {
            for entry in fs::read_dir(next).into_iter().flatten() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    open.push(path);
                    continue;
                }
                let name = path.strip_prefix(folder).unwrap().to_string_lossy();
                found.insert(name.replace('\\', "/"), fs::read_to_string(&path).unwrap());
            }
        }
        found
    }

    fn moved() -> BTreeMap<String, String> {
        let pairs = [
            ("accounts.dat", "accounts.dat"),
            ("backups/accounts.bak", "accounts.bak"),
            ("settings.dat", "settings.dat"),
            ("backups/settings.bak", "settings.bak"),
            ("pictures.dat", "pictures.dat"),
            (FILES[6], FILES[6]),
            (FILES[7], FILES[7]),
        ];
        pairs.map(|(to, from)| (to.into(), from.into())).into()
    }

    #[test]
    fn moves_everything_worth_keeping_and_leaves_nothing_behind() {
        let parent = tempfile::tempdir().unwrap();
        let (old, new) = (parent.path().join(OLD_NAME), parent.path().join(NAME));
        fill(&old, &FILES);
        move_in(&old, &new).unwrap();
        assert_eq!(files(&new), moved());
        assert!(!old.exists());
        take_over(&new).unwrap();
        assert_eq!(files(&new), moved());
    }

    #[test]
    fn carries_on_after_being_cut_off() {
        let parent = tempfile::tempdir().unwrap();
        let (old, new) = (parent.path().join(OLD_NAME), parent.path().join(NAME));
        fill(&old, &FILES);
        fs::create_dir_all(&new).unwrap();
        fs::rename(old.join("settings.dat"), new.join("settings.dat")).unwrap();
        move_in(&old, &new).unwrap();
        assert_eq!(files(&new), moved());
    }

    #[test]
    fn never_replaces_or_deletes_accounts() {
        let parent = tempfile::tempdir().unwrap();
        let (old, new) = (parent.path().join(OLD_NAME), parent.path().join(NAME));
        fill(&old, &["accounts.dat", "notes.txt"]);
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join("accounts.dat"), "newer").unwrap();
        move_in(&old, &new).unwrap();
        assert_eq!(files(&new)["accounts.dat"], "newer");
        let left: Vec<String> = files(&old).into_keys().collect();
        assert_eq!(left, ["accounts.dat", "notes.txt"]);
    }

    #[test]
    fn a_check_build_leaves_the_real_folder_alone() {
        let parent = tempfile::tempdir().unwrap();
        let old = parent.path().join(OLD_NAME);
        fill(&old, &FILES);
        let before = files(&old);
        take_over(&parent.path().join("local.accountmanager.check")).unwrap();
        assert_eq!(files(&old), before);
    }

    #[test]
    fn only_one_copy_can_use_a_folder() {
        let parent = tempfile::tempdir().unwrap();
        let folder = parent.path().join(NAME);
        let first = claim(&folder).unwrap();
        assert!(claim(&folder).is_err());
        drop(first);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        claim(&folder).unwrap();
    }
}
