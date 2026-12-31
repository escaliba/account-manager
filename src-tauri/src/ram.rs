use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use crypto_secretbox::aead::Aead;
use crypto_secretbox::{KeyInit, XSalsa20Poly1305};
use rfd::FileDialog;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha512};
use tauri::{Manager, Runtime, WebviewWindow};
use zeroize::Zeroizing;

use crate::backup::Contents;
use crate::dpapi;
use crate::error::{Error, Result};
use crate::journal;
use crate::prefs::Prefs;
use crate::roblox::clean_cookie;
use crate::store::{Account, DEFAULT_GROUP, Store};
use crate::watch::Watch;

const ENTROPY: &[u8] = b"ROBLOX ACCOUNT MANAGER | :) | BROUGHT TO YOU BUY ic3w0lf";
const PASSWORD_MARKS: [&[u8]; 2] = [
    b"Roblox Account Manager created by ic3w0lf22 @ github.com .......",
    b"Roblox Account Manager created by ic3w0lf2 and continued by niccdevs @ github.com .......",
];
const WINDOWS_MARK: &[u8] = &[1, 0, 0, 0, 0xD0, 0x8C, 0x9D, 0xDF, 1, 0x15, 0xD1, 0x11];
// niccsprojects' version and MultiAlt keep a key next to the file when there's no password
const KEY_ENTROPIES: [&[u8]; 2] = [b"ram-vault-master-key-v1", b"RAM4 vault master key v1"];
const SALT: usize = 16;
const NONCE: usize = 24;
const PASSES: u32 = 6;
const MEMORY_KIB: u32 = 128 * 1024;
const LARGEST: u64 = 64 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct Source {
    file: Vec<u8>,
    key: Option<Vec<u8>>,
    sections: Option<Vec<u8>>,
}

#[derive(Default)]
pub struct Waiting(Mutex<Option<Source>>);

impl Waiting {
    fn get(&self) -> Option<Source> {
        let source = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        source.clone()
    }

    fn set(&self, source: Option<Source>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = source;
    }
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    Password,
    Done { added: usize, known: usize },
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Row {
    id: Option<String>,
    #[serde(rename = "UserID", alias = "UserId")]
    user_id: i64,
    username: Option<String>,
    display_name: Option<String>,
    security_token: Option<String>,
    encrypted_cookie: Option<String>,
    password: Option<String>,
    alias: Option<String>,
    description: Option<String>,
    group: Option<String>,
    #[serde(rename = "BrowserTrackerID", alias = "BrowserTrackerId")]
    tracker: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Section {
    name: String,
    account_ids: Vec<String>,
}

#[derive(Deserialize)]
struct KeyFile {
    dpapi: Option<String>,
}

impl Source {
    pub fn dropped(file: Vec<u8>) -> Self {
        Self {
            file,
            ..Self::default()
        }
    }

    fn at(path: &Path) -> Result<Self> {
        Ok(Self {
            file: load(path)?,
            key: load(&path.with_extension("key")).ok(),
            sections: load(&path.with_file_name("sections.json")).ok(),
        })
    }

    fn accounts(&self, password: Option<&str>) -> Result<Option<Vec<Account>>> {
        let sealed = PASSWORD_MARKS
            .iter()
            .find_map(|mark| self.file.strip_prefix(*mark));
        let plain = match (sealed, password) {
            (Some(sealed), Some(password)) => {
                unseal(sealed, password).ok_or(Error::WrongPassword)?
            }
            (Some(sealed), None) => {
                let key = self.key.as_deref().and_then(own_key);
                match key.and_then(|key| unseal(sealed, &key)) {
                    Some(plain) => plain,
                    None => return Ok(None),
                }
            }
            _ if self.file.starts_with(WINDOWS_MARK) => {
                let plain = dpapi::unprotect_with(&self.file, ENTROPY);
                plain.map_err(|_| Error::OtherPc)?
            }
            _ => self.file.clone(),
        };
        self.read(&Zeroizing::new(plain)).map(Some)
    }

    fn read(&self, plain: &[u8]) -> Result<Vec<Account>> {
        let plain = plain.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(plain);
        let rows: Vec<Row> = serde_json::from_slice(plain).map_err(|_| Error::NoAccountsInFile)?;
        let is_other_pc = rows.iter().any(|row| row.encrypted_cookie.is_some());
        let sections = self.sections();
        let mut seen = HashSet::new();
        let mut found: Vec<(String, Account)> = rows
            .into_iter()
            .filter_map(|row| {
                let section = row.id.as_ref().and_then(|id| sections.get(id));
                let sorted_as = row.group.clone().unwrap_or_default();
                let shown = section.map_or_else(|| without_number(&sorted_as), String::as_str);
                let account = row.into_account(shown.trim())?;
                seen.insert(account.user_id).then_some((sorted_as, account))
            })
            .collect();
        if found.iter().all(|(_, account)| account.cookie.is_empty()) {
            return Err(match is_other_pc {
                true => Error::OtherPc,
                false => Error::NoAccountsInFile,
            });
        }
        // RAM sorts its groups by name, numbers in front included
        found.sort_by(|(one, _), (other, _)| one.cmp(other));
        Ok(found.into_iter().map(|(_, account)| account).collect())
    }

    fn sections(&self) -> HashMap<String, String> {
        let sections = self.sections.as_deref().unwrap_or(b"[]");
        let sections: Vec<Section> = serde_json::from_slice(sections).unwrap_or_default();
        let of = |it: Section| {
            let ids = it.account_ids.into_iter();
            ids.map(move |id| (id, it.name.clone()))
        };
        sections.into_iter().flat_map(of).collect()
    }
}

impl Row {
    fn into_account(self, group: &str) -> Option<Account> {
        let user_id = u64::try_from(self.user_id).ok().filter(|id| *id > 0)?;
        let username = self.username.filter(|name| !name.is_empty())?;
        let cookie = self.security_token;
        let cookie = cookie.or_else(|| vault_cookie(self.encrypted_cookie?));
        let tracker_id = self.tracker.and_then(|it| it.parse().ok());
        Some(Account {
            user_id,
            display_name: self.display_name.unwrap_or_else(|| username.clone()),
            username,
            cookie: cookie.and_then(|it| clean_cookie(&it)).unwrap_or_default(),
            tracker_id: tracker_id
                .filter(|id| *id > 0)
                .unwrap_or_else(Account::new_tracker_id),
            password: self.password.unwrap_or_default(),
            alias: self.alias.unwrap_or_default().trim().to_owned(),
            description: self.description.unwrap_or_default().trim_end().to_owned(),
            group: match group {
                DEFAULT_GROUP => String::new(),
                group => group.to_owned(),
            },
            last_used: 0,
        })
    }
}

fn load(path: &Path) -> Result<Vec<u8>> {
    let unreadable = |error: std::io::Error| Error::BackupUnreadable(error.to_string());
    if fs::metadata(path).map_err(unreadable)?.len() > LARGEST {
        return Err(Error::NoAccountsInFile);
    }
    fs::read(path).map_err(unreadable)
}

fn vault_cookie(saved: String) -> Option<String> {
    match BASE64_STANDARD.decode(&saved) {
        Ok(sealed) if sealed.starts_with(WINDOWS_MARK) => {
            String::from_utf8(dpapi::unprotect(&sealed).ok()?).ok()
        }
        _ => Some(saved),
    }
}

// RAM users number their groups to sort them, and RAM hides those numbers
fn without_number(name: &str) -> &str {
    let rest = name.trim_start_matches(|it: char| it.is_ascii_digit());
    let is_number = (1..=3).contains(&(name.len() - rest.len()));
    match is_number && !rest.trim().is_empty() {
        true => rest,
        false => name,
    }
}

fn own_key(file: &[u8]) -> Option<Zeroizing<String>> {
    let sealed = serde_json::from_slice::<KeyFile>(file).ok()?.dpapi?;
    let sealed: Option<Vec<u8>> = (0..sealed.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(sealed.get(at..at + 2)?, 16).ok())
        .collect();
    let sealed = sealed?;
    let key = KEY_ENTROPIES
        .iter()
        .find_map(|entropy| dpapi::unprotect_with(&sealed, entropy).ok())?;
    let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
    Some(Zeroizing::new(format!("ram-master-v1|{hex}")))
}

fn key_of(password: &str, salt: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
    let params = Params::new(MEMORY_KIB, PASSES, 1, Some(32)).ok()?;
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2i, Version::V0x13, params)
        .hash_password_into(&Sha512::digest(password), salt, &mut *key)
        .ok()?;
    Some(key)
}

fn unseal(sealed: &[u8], password: &str) -> Option<Vec<u8>> {
    let (salt, rest) = sealed.split_at_checked(SALT)?;
    let (nonce, text) = rest.split_at_checked(NONCE)?;
    let key = key_of(password, salt)?;
    let nonce: [u8; NONCE] = nonce.try_into().ok()?;
    XSalsa20Poly1305::new(&(*key).into())
        .decrypt(&nonce.into(), text)
        .ok()
}

pub fn pick<R: Runtime>(window: &WebviewWindow<R>) -> Result<Option<Outcome>> {
    window.state::<Store>().everything()?;
    match ask_which(window) {
        Some(path) => add(window, Source::at(&path)?, None).map(Some),
        None => Ok(None),
    }
}

pub fn add<R: Runtime>(
    window: &WebviewWindow<R>,
    source: Source,
    password: Option<&str>,
) -> Result<Outcome> {
    let waiting = window.state::<Waiting>();
    let Some(mut accounts) = source.accounts(password)? else {
        waiting.set(Some(source));
        return Ok(Outcome::Password);
    };
    if !window.state::<Prefs>().settings().save_passwords {
        accounts.iter_mut().for_each(|it| it.password.clear());
    }
    let restored = window.state::<Store>().bring_in(Contents {
        accounts,
        ..Contents::default()
    })?;
    waiting.set(None);
    let (added, known) = (restored.added, restored.known);
    journal::note(format!("Brought {added} accounts over, {known} were here"));
    window.state::<Watch>().look_soon();
    Ok(Outcome::Done { added, known })
}

pub fn unlock<R: Runtime>(window: &WebviewWindow<R>, password: &str) -> Result<Outcome> {
    let source = window.state::<Waiting>().get();
    add(
        window,
        source.ok_or(Error::NoAccountsInFile)?,
        Some(password),
    )
}

#[cfg(debug_assertions)]
fn check_file() -> Option<PathBuf> {
    std::env::var_os("CHECK_RAM_FILE").map(PathBuf::from)
}

#[cfg(not(debug_assertions))]
fn check_file() -> Option<PathBuf> {
    None
}

fn ask_which<R: Runtime>(window: &WebviewWindow<R>) -> Option<PathBuf> {
    let dialog = FileDialog::new()
        .set_parent(window)
        .add_filter("AccountData.json", &["json"])
        .add_filter("All files", &["*"]);
    // Roblox Vault hides its file there, RAM has it in its own folder
    let vault = window.path().config_dir().ok();
    let vault = vault.map(|it| it.join("RobloxVault"));
    let dialog = match vault.filter(|it| it.join("accounts.json").exists()) {
        Some(folder) => dialog.set_directory(folder),
        None => dialog,
    };
    check_file().or_else(|| dialog.pick_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(letter: &str) -> String {
        format!("_|WARNING:-DO-NOT-SHARE.|_{}", letter.repeat(200))
    }

    fn list() -> String {
        let (a, b) = (cookie("A"), cookie("B"));
        format!(
            r#"[{{"Valid":true,"SecurityToken":"{a}","Username":"First","LastUse":"2024-01-01T00:00:00","Group":"002 Alts","UserID":11,"Fields":{{}},"BrowserTrackerID":"123456789012","Alias":"one","Description":"line\nline","Password":"pw"}},
            {{"Valid":true,"SecurityToken":"{b}","Username":"Second","Group":"001 Mains","UserID":12,"BrowserTrackerID":null,"Alias":null,"Description":"","Password":""}},
            {{"SecurityToken":"","Username":"Third","UserID":13}},
            {{"SecurityToken":"{b}","Username":"Again","UserID":12}},
            {{"SecurityToken":"{b}","Username":"Nobody","UserID":0}}]"#
        )
    }

    fn seal(plain: &str, password: &str, mark: &[u8]) -> Vec<u8> {
        let (salt, nonce) = ([7; SALT], [9; NONCE]);
        let cipher = XSalsa20Poly1305::new(&(*key_of(password, &salt).unwrap()).into());
        let text = cipher.encrypt(&nonce.into(), plain.as_bytes()).unwrap();
        [mark, &salt, &nonce, &text].concat()
    }

    fn check(accounts: &[Account]) {
        let names: Vec<_> = accounts.iter().map(|it| it.username.as_str()).collect();
        assert_eq!(names, ["Third", "Second", "First"]);
        let [third, second, first] = accounts else {
            unreachable!()
        };
        assert_eq!((third.group.as_str(), third.cookie.as_str()), ("", ""));
        assert_eq!(second.group, "Mains");
        assert!(second.tracker_id > 0);
        assert_eq!((first.cookie.clone(), first.user_id), (cookie("A"), 11));
        assert_eq!(
            (first.group.as_str(), first.alias.as_str()),
            ("Alts", "one")
        );
        assert_eq!(first.description, "line\nline");
        assert_eq!(
            (first.password.as_str(), first.tracker_id),
            ("pw", 123_456_789_012)
        );
    }

    #[test]
    fn opens_what_ram_and_its_forks_write() {
        let windows = dpapi::protect_with(list().as_bytes(), ENTROPY).unwrap();
        for file in [list().into_bytes(), windows] {
            check(&Source::dropped(file).accounts(None).unwrap().unwrap());
        }
        for mark in PASSWORD_MARKS {
            let source = Source::dropped(seal(&list(), "hunter22", mark));
            assert!(source.accounts(None).unwrap().is_none());
            let wrong = source.accounts(Some("hunter2"));
            assert!(matches!(wrong, Err(Error::WrongPassword)));
            check(&source.accounts(Some("hunter22")).unwrap().unwrap());
        }
    }

    #[test]
    fn finds_the_key_next_to_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("AccountData.json");
        let hex = |bytes: &[u8]| {
            bytes
                .iter()
                .map(|it| format!("{it:02x}"))
                .collect::<String>()
        };
        let secret = format!("ram-master-v1|{}", hex(&[5; 32]));
        fs::write(&path, seal(&list(), &secret, PASSWORD_MARKS[0])).unwrap();
        assert!(Source::at(&path).unwrap().accounts(None).unwrap().is_none());
        for entropy in KEY_ENTROPIES {
            let key = hex(&dpapi::protect_with(&[5; 32], entropy).unwrap());
            let file = format!(r#"{{"v":1,"dpapi":"{key}","device":"00"}}"#);
            fs::write(folder.path().join("AccountData.key"), file).unwrap();
            check(&Source::at(&path).unwrap().accounts(None).unwrap().unwrap());
        }
    }

    #[test]
    fn opens_roblox_vault() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("accounts.json");
        let sealed = BASE64_STANDARD.encode(dpapi::protect(cookie("A").as_bytes()).unwrap());
        let list = |cookie: &str| {
            format!(
                r#"[{{"Id":"x1","DisplayName":"Shown","Username":"First","EncryptedCookie":"{cookie}","UserId":11,"Description":"note","RobuxBalance":-1}}]"#
            )
        };
        let sections = r#"[{"Id":"s","Name":"Rogue","AccountIds":["x1"]}]"#;
        fs::write(folder.path().join("sections.json"), sections).unwrap();
        fs::write(&path, list(&sealed)).unwrap();
        let accounts = Source::at(&path).unwrap().accounts(None).unwrap().unwrap();
        assert_eq!(accounts[0].cookie, cookie("A"));
        assert_eq!(
            (&*accounts[0].group, &*accounts[0].display_name),
            ("Rogue", "Shown")
        );
        let mut foreign = dpapi::protect(cookie("A").as_bytes()).unwrap();
        *foreign.last_mut().unwrap() ^= 1;
        let foreign = list(&BASE64_STANDARD.encode(foreign));
        let elsewhere = Source::dropped(foreign.into_bytes());
        assert!(matches!(elsewhere.accounts(None), Err(Error::OtherPc)));
    }

    #[test]
    fn other_files_are_refused() {
        for file in [
            &b""[..],
            b"[]",
            b"hello",
            b"{\"a\":1}",
            b"\x89PNG",
            b"[{\"UserID\":1}]",
        ] {
            let read = Source::dropped(file.to_vec()).accounts(None);
            assert!(matches!(read, Err(Error::NoAccountsInFile)), "{file:?}");
        }
        let mut broken = dpapi::protect_with(list().as_bytes(), ENTROPY).unwrap();
        *broken.last_mut().unwrap() ^= 1;
        let read = Source::dropped(broken).accounts(None);
        assert!(matches!(read, Err(Error::OtherPc)));
        let cut = Source::dropped(PASSWORD_MARKS[0].to_vec());
        assert!(matches!(cut.accounts(Some("x")), Err(Error::WrongPassword)));
    }

    #[test]
    fn group_numbers_are_hidden_like_in_ram() {
        let names = ["001 Main", "1Main", "Main", "100", "2024 old", ""];
        let shown = names.map(|name| without_number(name).trim());
        assert_eq!(shown, ["Main", "Main", "Main", "100", "2024 old", ""]);
    }
}
