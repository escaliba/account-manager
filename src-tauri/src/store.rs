use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::backup::{Contents, Restored};
use crate::error::{Error, Result};
use crate::hello::Hello;
use crate::inside::{Group, Inside, Layout, Lock, Opened, Part};
use crate::roblox::User;
use crate::seal::Key;
use crate::vault::Vault;

const DAYS_KEPT: usize = 7;
const SHORTEST_PASSWORD: usize = 8;

pub const DEFAULT_GROUP: &str = "Default";

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Account {
    pub user_id: u64,
    pub username: String,
    pub display_name: String,
    pub cookie: String,
    pub tracker_id: u64,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub alias: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub last_used: u64,
}

impl Account {
    pub fn new_tracker_id() -> u64 {
        rand::random_range(100_000_000_000..1_000_000_000_000)
    }

    pub fn group(&self) -> &str {
        match self.group.as_str() {
            "" => DEFAULT_GROUP,
            group => group,
        }
    }
}

#[derive(Default, Serialize)]
pub struct LockView {
    pub has_password: bool,
    pub app_locked: bool,
    pub locked: bool,
    pub whole_app: bool,
    pub groups: Vec<Group>,
    pub hello: bool,
}

pub struct Store(Vault<Inside>);

impl Store {
    pub fn open(path: PathBuf) -> Self {
        Self(Vault::open(path, DAYS_KEPT))
    }

    pub fn restored(&self) -> bool {
        self.0.restored()
    }

    pub fn keep_before_update(&self, version: &str) -> Result<()> {
        self.0.keep_before_update(version)
    }

    pub fn lock_view(&self) -> LockView {
        let view = self.0.look(|inside| LockView {
            has_password: !matches!(inside.lock, Lock::None),
            app_locked: inside.app.is_locked(),
            locked: inside.lock.is_locked(),
            whole_app: inside.whole_app(),
            groups: match inside.app.is_locked() {
                true => Vec::new(),
                false => inside.groups(),
            },
            hello: inside.hello.is_some(),
        });
        view.unwrap_or_default()
    }

    pub fn is_locked(&self) -> bool {
        self.0
            .look(|inside| inside.lock.is_locked())
            .unwrap_or(false)
    }

    pub fn can_lock(&self) -> bool {
        let can_lock = self.0.look(|inside| {
            let has_groups = !inside.locked_groups.is_empty();
            matches!(inside.app, Lock::Open(_))
                || has_groups && matches!(inside.lock, Lock::Open(_))
        });
        can_lock.unwrap_or(false)
    }

    pub fn is_held(&self, part: Part) -> bool {
        self.0.look(|inside| inside.is_held(part)).unwrap_or(false)
    }

    pub fn all(&self) -> Result<Vec<Account>> {
        self.0.look(|inside| {
            if inside.app.is_locked() {
                return Err(Error::Locked);
            }
            if !inside.lock.is_locked() {
                return Ok(inside.accounts.clone());
            }
            let readable = inside.accounts.iter().filter(|it| !inside.is_secret(it));
            Ok(readable.cloned().collect())
        })?
    }

    pub fn readable_ids(&self) -> HashSet<u64> {
        let ids = self.all().unwrap_or_default();
        ids.iter().map(|it| it.user_id).collect()
    }

    pub fn tracker_ids(&self) -> HashMap<u64, u64> {
        let locked = self.lock_view().groups.into_iter();
        let locked = locked.flat_map(|group| group.accounts);
        let mut tracker_ids: HashMap<u64, u64> =
            locked.map(|it| (it.user_id, it.tracker_id)).collect();
        let open = self.all().unwrap_or_default();
        tracker_ids.extend(open.iter().map(|it| (it.user_id, it.tracker_id)));
        tracker_ids
    }

    pub fn check(&self, user_ids: &[u64]) -> Result<()> {
        let known: HashSet<u64> = self.all()?.iter().map(|it| it.user_id).collect();
        match user_ids.iter().all(|user_id| known.contains(user_id)) {
            true => Ok(()),
            false => Err(Error::UnknownAccount),
        }
    }

    pub fn can_add(&self) -> Result<()> {
        self.all()?;
        let shut = self.0.look(|inside| {
            let default = Account::default();
            inside.lock.is_locked() && inside.is_secret(&default)
        })?;
        match shut {
            true => Err(Error::GroupLocked(DEFAULT_GROUP.into())),
            false => Ok(()),
        }
    }

    pub fn get(&self, user_id: u64) -> Result<Account> {
        self.find(|account| account.user_id == user_id)
    }

    pub fn find(&self, wanted: impl Fn(&Account) -> bool) -> Result<Account> {
        let found = self.all()?.into_iter().find(wanted);
        found.ok_or(Error::UnknownAccount)
    }

    pub fn in_memory(&self) -> Vec<Account> {
        self.0
            .look(|inside| inside.accounts.clone())
            .unwrap_or_default()
    }

    pub fn ids_in(&self, part: Part) -> Vec<u64> {
        self.0
            .look(|inside| inside.ids_in(part))
            .unwrap_or_default()
    }

    pub fn get_in_memory(&self, user_id: u64) -> Result<Account> {
        let found = self.0.look(|inside| {
            let account = inside.accounts.iter().find(|it| it.user_id == user_id);
            account.cloned().ok_or(match inside.lock.is_locked() {
                true => Error::Locked,
                false => Error::UnknownAccount,
            })
        });
        found?
    }

    pub fn edit_in_memory(&self, user_id: u64, edit: impl FnOnce(&mut Account)) -> Result<()> {
        self.update(|inside| find(&mut inside.accounts, user_id).map(edit))
    }

    pub fn log_in(&self, user: User, cookie: String, password: Option<String>) -> Result<Account> {
        self.change(|accounts| {
            let place = accounts
                .iter()
                .position(|saved| saved.user_id == user.id)
                .unwrap_or_else(|| {
                    accounts.push(Account {
                        user_id: user.id,
                        tracker_id: Account::new_tracker_id(),
                        ..Account::default()
                    });
                    accounts.len() - 1
                });
            let saved = &mut accounts[place];
            saved.username = user.name;
            saved.display_name = user.display_name;
            saved.cookie = cookie;
            if let Some(password) = password {
                saved.password = password;
            }
            Ok(saved.clone())
        })
    }

    pub fn edit(&self, user_id: u64, edit: impl FnOnce(&mut Account)) -> Result<()> {
        self.change(|accounts| find(accounts, user_id).map(edit))
    }

    pub fn move_to(&self, user_ids: &[u64], group: &str, before: Option<u64>) -> Result<()> {
        let group = match group.trim() {
            DEFAULT_GROUP => "",
            group => group,
        };
        self.change(|accounts| {
            for account in accounts.iter_mut() {
                if user_ids.contains(&account.user_id) {
                    account.group = group.to_owned();
                }
            }
            let Some(before) = before.filter(|id| !user_ids.contains(id)) else {
                return Ok(());
            };
            let (moved, mut rest): (Vec<_>, Vec<_>) = std::mem::take(accounts)
                .into_iter()
                .partition(|account| user_ids.contains(&account.user_id));
            let place = rest
                .iter()
                .position(|account| account.user_id == before)
                .unwrap_or(rest.len());
            rest.splice(place..place, moved);
            *accounts = rest;
            Ok(())
        })
    }

    pub fn remove(&self, user_ids: &[u64]) -> Result<()> {
        self.change(|accounts| {
            accounts.retain(|account| !user_ids.contains(&account.user_id));
            Ok(())
        })
    }

    pub fn everything(&self) -> Result<Contents> {
        self.0.look(|inside| match inside.lock.is_locked() {
            true => Err(Error::Locked),
            false => Ok(Contents {
                accounts: inside.accounts.clone(),
                locked_groups: inside.locked_groups.clone(),
                layout: inside.layout.clone(),
                ..Contents::default()
            }),
        })?
    }

    pub fn bring_in(&self, contents: Contents) -> Result<Restored> {
        self.update(|inside| {
            if inside.lock.is_locked() {
                return Err(Error::Locked);
            }
            let had = |group: &String| inside.accounts.iter().any(|it| it.group() == group);
            let mut groups = contents.locked_groups;
            groups.retain(|group| !had(group));
            let known: HashSet<u64> = inside.accounts.iter().map(|it| it.user_id).collect();
            let mut fresh = contents.accounts;
            let all = fresh.len();
            fresh.retain(|it| !known.contains(&it.user_id));
            groups.retain(|group| fresh.iter().any(|it| it.group() == group));
            if inside.accounts.is_empty() {
                inside.layout = contents.layout;
            }
            let added = fresh.len();
            inside.accounts.extend(fresh);
            let unlocked = match inside.lock {
                Lock::Open(_) => {
                    inside.locked_groups.extend(groups);
                    Vec::new()
                }
                _ => groups,
            };
            Ok(Restored {
                added,
                known: all - added,
                unlocked,
            })
        })
    }

    pub fn unlock(&self, password: &str) -> Result<()> {
        let (app, lock) = self
            .0
            .look(|inside| (inside.app.clone(), inside.lock.clone()))?;
        // making the key takes a moment, so nothing else waits for it
        let key = match (app, lock) {
            (Lock::Held(key), _) => key.again(password),
            (Lock::Shut(envelope), _) => Key::of(&envelope, password),
            (_, Lock::Held(key)) => key.again(password),
            (_, Lock::Shut(sealed)) => Key::of(&sealed.envelope, password),
            _ => return Ok(()),
        };
        self.open_with(key.ok_or(Error::WrongPassword)?, Error::WrongPassword)
    }

    pub fn unlock_with_hello(&self, sign: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Result<()> {
        let hello = self.0.look(|inside| inside.hello.clone())?;
        let key = hello.ok_or(Error::HelloChanged)?.unwrap(sign)?;
        self.open_with(key, Error::HelloChanged)
    }

    pub fn use_hello(&self, sign: impl FnOnce(&[u8]) -> Result<Vec<u8>>) -> Result<()> {
        let Lock::Open(key) = self.0.look(|inside| inside.lock.clone())? else {
            return Err(Error::Locked);
        };
        let hello = Hello::wrap(&key, sign)?;
        self.update(|inside| match &inside.lock {
            // the password may have changed while the prompt was open
            Lock::Open(now) if now.is(&key) => {
                inside.hello = Some(hello);
                Ok(())
            }
            _ => Err(Error::Locked),
        })
    }

    pub fn forget_hello(&self) -> Result<()> {
        self.update(|inside| {
            inside.hello = None;
            Ok(())
        })
    }

    pub fn set_layout(&self, layout: Layout) -> Result<()> {
        self.update(|inside| {
            if inside.app.is_locked() {
                return Err(Error::Locked);
            }
            inside.layout = layout;
            Ok(())
        })
    }

    pub fn layout(&self) -> Layout {
        let layout = self.0.look(|inside| match inside.app.is_locked() {
            true => Layout::default(),
            false => inside.layout.clone(),
        });
        layout.unwrap_or_default()
    }

    fn open_with(&self, key: Key, wrong: Error) -> Result<()> {
        let needs_saving = self.0.change_unsaved(|inside| {
            match inside.open(key).map_err(Error::StoreUnreadable)? {
                Opened::WrongKey => Err(wrong),
                Opened::Good => Ok(inside.has_doubles()),
                Opened::Outdated => Ok(true),
            }
        })?;
        if needs_saving {
            self.update(|inside| {
                inside.merge_doubles();
                Ok(())
            })?;
        }
        Ok(())
    }

    pub fn lock(&self, part: Part) -> Result<()> {
        self.0.change_unsaved(|inside| {
            if part == Part::App {
                inside.app.hold();
            }
            inside.lock.hold();
            Ok(())
        })
    }

    pub fn let_go(&self, part: Part) -> Result<()> {
        self.0
            .change_unsaved(|inside| inside.let_go(part).map_err(Error::StoreWrite))
    }

    pub fn set_password(&self, current: &str, new: Option<&str>, whole_app: bool) -> Result<()> {
        if new.is_some_and(|new| new.chars().count() < SHORTEST_PASSWORD) {
            return Err(Error::BadSetting("Password needs 8 or more letters"));
        }
        // the app and its groups are two locks
        for _ in 0..2 {
            self.unlock(current)?;
        }
        let first = match self.0.look(|inside| inside.lock.clone())? {
            Lock::None => true,
            Lock::Open(key) if key.belongs_to(current) => false,
            Lock::Open(_) => return Err(Error::WrongPassword),
            Lock::Held(_) | Lock::Shut(_) => return Err(Error::Locked),
        };
        let key = new.map(Key::new).transpose().map_err(Error::StoreWrite)?;
        self.update(|inside| {
            if inside.lock.is_locked() {
                return Err(Error::Locked);
            }
            // it wraps the old key
            inside.hello = None;
            match key {
                Some(key) => {
                    if inside.whole_app() || first && whole_app {
                        inside.app = Lock::Open(key.for_app());
                    }
                    inside.lock = Lock::Open(key);
                }
                None => {
                    inside.app = Lock::None;
                    inside.lock = Lock::None;
                    inside.locked_groups.clear();
                }
            }
            Ok(())
        })?;
        // older copies would still open with the old password, or without one
        self.0.forget_copies();
        Ok(())
    }

    pub fn lock_group(&self, group: &str, wanted: bool) -> Result<()> {
        self.update(|inside| {
            inside.open_key()?;
            inside.locked_groups.retain(|name| name != group);
            if wanted {
                inside.locked_groups.push(group.to_owned());
            }
            Ok(())
        })
    }

    pub fn lock_whole_app(&self, wanted: bool) -> Result<()> {
        self.update(|inside| {
            let key = inside.open_key()?.for_app();
            inside.app = match wanted {
                true => Lock::Open(key),
                false => Lock::None,
            };
            Ok(())
        })
    }

    fn change<R>(&self, edit: impl FnOnce(&mut Vec<Account>) -> Result<R>) -> Result<R> {
        self.update(|inside| {
            if inside.app.is_locked() {
                return Err(Error::Locked);
            }
            if !inside.lock.is_locked() {
                return edit(&mut inside.accounts);
            }
            let secret = inside.take_secret();
            let outcome = edit(&mut inside.accounts)?;
            if let Some(moved) = inside.accounts.iter().find(|it| inside.is_secret(it)) {
                return Err(Error::GroupLocked(moved.group().to_owned()));
            }
            inside.accounts.extend(secret);
            Ok(outcome)
        })
    }

    fn update<R>(&self, edit: impl FnOnce(&mut Inside) -> Result<R>) -> Result<R> {
        let mut newly_secret = false;
        let outcome = self.0.change(|inside| {
            let (before, whole_app) = (inside.depths(), inside.whole_app());
            let outcome = edit(inside)?;
            inside.tidy();
            let after = inside.depths();
            let deeper = |(id, depth)| before.get(id).is_some_and(|it| it < depth);
            newly_secret = after.iter().any(deeper) || inside.whole_app() && !whole_app;
            Ok(outcome)
        })?;
        if newly_secret {
            // older copies still show these accounts or group names without the password
            self.0.forget_copies();
        }
        Ok(outcome)
    }
}

impl Inside {
    fn open_key(&self) -> Result<&Key> {
        match &self.lock {
            Lock::Open(key) => Ok(key),
            Lock::None => Err(Error::BadSetting("Set a password first")),
            Lock::Held(_) | Lock::Shut(_) => Err(Error::Locked),
        }
    }
}

fn find(accounts: &mut [Account], user_id: u64) -> Result<&mut Account> {
    accounts
        .iter_mut()
        .find(|saved| saved.user_id == user_id)
        .ok_or(Error::UnknownAccount)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seal;
    use std::fs;

    fn user(id: u64, name: &str) -> User {
        User {
            id,
            name: name.into(),
            display_name: String::new(),
        }
    }

    fn store(folder: &tempfile::TempDir, ids: &[u64]) -> Store {
        let store = Store::open(folder.path().join("nested").join("accounts.dat"));
        for id in ids {
            store
                .log_in(
                    user(*id, &format!("user{id}")),
                    format!("cookie-{id}"),
                    None,
                )
                .unwrap();
        }
        store
    }

    fn order(store: &Store) -> Vec<u64> {
        store.all().unwrap().iter().map(|it| it.user_id).collect()
    }

    #[test]
    fn survives_a_restart_without_plaintext_cookies() {
        let folder = tempfile::tempdir().unwrap();
        store(&folder, &[1, 2]).remove(&[1]).unwrap();
        let path = folder.path().join("nested").join("accounts.dat");
        let raw = fs::read(&path).unwrap();
        assert!(!raw.windows(6).any(|part| part == b"cookie"));
        let saved = Store::open(path).all().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].cookie, "cookie-2");
    }

    #[test]
    fn logging_in_again_only_replaces_the_login() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder, &[1]);
        let tracker_id = store.get(1).unwrap().tracker_id;
        store
            .edit(1, |account| account.description = "druid".into())
            .unwrap();
        store
            .log_in(user(1, "user1"), "newer".into(), Some("hunter22".into()))
            .unwrap();
        store
            .log_in(user(1, "renamed"), "new".into(), None)
            .unwrap();
        let saved = store.all().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].cookie, "new");
        assert_eq!(saved[0].username, "renamed");
        assert_eq!(saved[0].password, "hunter22");
        assert_eq!(saved[0].description, "druid");
        assert_eq!(saved[0].tracker_id, tracker_id);
    }

    #[test]
    fn reads_accounts_saved_by_the_first_version() {
        let old =
            r#"[{"user_id":1,"username":"a","display_name":"A","cookie":"c","tracker_id":7}]"#;
        let accounts: Vec<Account> = serde_json::from_str(old).unwrap();
        assert_eq!(accounts[0].tracker_id, 7);
        assert_eq!(accounts[0].group(), DEFAULT_GROUP);
    }

    #[test]
    fn moves_several_accounts_in_front_of_another() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder, &[1, 2, 3, 4]);
        store.move_to(&[4, 2], "fresh", Some(1)).unwrap();
        assert_eq!(order(&store), [2, 4, 1, 3]);
        assert_eq!(store.get(4).unwrap().group(), "fresh");
        assert_eq!(store.get(1).unwrap().group(), DEFAULT_GROUP);
        store.move_to(&[4], DEFAULT_GROUP, Some(4)).unwrap();
        assert_eq!(order(&store), [2, 4, 1, 3]);
        assert_eq!(store.get(4).unwrap().group, "");
    }

    const PASSWORD: &str = "long enough";

    fn grouped(folder: &tempfile::TempDir) -> Store {
        let store = store(folder, &[1, 2, 3]);
        store.move_to(&[2, 3], "Mains", None).unwrap();
        store.set_password("", Some(PASSWORD), false).unwrap();
        store.lock_group("Mains", true).unwrap();
        store
    }

    fn reopen(folder: &tempfile::TempDir) -> Store {
        Store::open(folder.path().join("nested").join("accounts.dat"))
    }

    fn every_file(folder: &tempfile::TempDir) -> Vec<String> {
        let nested = folder.path().join("nested");
        [nested.clone(), nested.join("backups")]
            .iter()
            .flat_map(|folder| fs::read_dir(folder).into_iter().flatten())
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_file())
            .map(|path| crate::dpapi::unprotect(&fs::read(path).unwrap()).unwrap())
            .map(|plain| String::from_utf8_lossy(&plain).into_owned())
            .collect()
    }

    fn names(group: &Group) -> Vec<&str> {
        assert!(group.accounts.iter().all(|it| it.tracker_id > 0));
        let names = group.accounts.iter().map(|it| it.username.as_str());
        names.collect()
    }

    #[test]
    fn an_older_file_gets_its_names_with_the_next_unlock() {
        let folder = tempfile::tempdir().unwrap();
        grouped(&folder);
        let path = folder.path().join("nested").join("accounts.dat");
        let plain = crate::dpapi::unprotect(&fs::read(&path).unwrap()).unwrap();
        let mut file: serde_json::Value = serde_json::from_slice(&plain).unwrap();
        let group = file["groups"][0].as_object_mut().unwrap();
        group.remove("accounts").unwrap();
        let old = crate::dpapi::protect(&serde_json::to_vec(&file).unwrap()).unwrap();
        fs::write(&path, old).unwrap();

        let store = reopen(&folder);
        let groups = store.lock_view().groups;
        assert!(groups[0].count == 2 && groups[0].accounts.is_empty());
        store.unlock(PASSWORD).unwrap();
        assert_eq!(order(&store), [1, 2, 3]);
        let again = reopen(&folder).lock_view().groups;
        assert_eq!(names(&again[0]), ["user2", "user3"]);
    }

    #[test]
    fn a_locked_group_is_unreadable_and_the_rest_works_without_a_password() {
        let folder = tempfile::tempdir().unwrap();
        grouped(&folder);
        let store = reopen(&folder);
        assert_eq!(order(&store), [1]);
        assert!(matches!(store.get(2), Err(Error::UnknownAccount)));
        assert_eq!(store.in_memory().len(), 1);
        let view = store.lock_view();
        assert!(view.has_password && view.locked && !view.whole_app);
        assert_eq!(view.groups.len(), 1);
        assert!(view.groups[0].name == "Mains" && view.groups[0].count == 2);
        assert_eq!(names(&view.groups[0]), ["user2", "user3"]);
        let known = store.tracker_ids();

        store
            .edit(1, |account| account.description = "still works".into())
            .unwrap();
        assert!(matches!(
            store.move_to(&[1], "Mains", None),
            Err(Error::GroupLocked(name)) if name == "Mains"
        ));
        assert!(matches!(
            store.unlock("wrong one"),
            Err(Error::WrongPassword)
        ));
        store.unlock(PASSWORD).unwrap();
        assert_eq!(order(&store), [1, 2, 3]);
        assert_eq!(store.get(3).unwrap().cookie, "cookie-3");
        assert_eq!(store.get(1).unwrap().description, "still works");
        assert!(known.len() == 3 && known[&2] == store.get(2).unwrap().tracker_id);
        store.lock_whole_app(true).unwrap();
        store.lock(Part::App).unwrap();
        assert!(store.tracker_ids().is_empty());
    }

    #[test]
    fn no_file_keeps_a_locked_account_readable() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        store
            .edit(2, |account| account.description = "note-2".into())
            .unwrap();
        let clean = |name: &str| every_file(&folder).iter().all(|text| !text.contains(name));
        assert!(clean("cookie-2") && clean("cookie-3") && clean("note-2"));
        assert!(!clean("cookie-1") && !clean("user2"));
        store.move_to(&[1], "Mains", None).unwrap();
        assert!(clean("cookie-1"));
        store.lock_whole_app(true).unwrap();
        assert!(clean("Mains") && clean("user2"));
        assert!(every_file(&folder).len() >= 2);
    }

    #[test]
    fn locking_forgets_the_accounts_unless_they_are_still_running() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        assert_eq!(store.ids_in(Part::Groups), [2, 3]);
        store.lock(Part::App).unwrap();
        assert!(store.is_locked() && store.is_held(Part::Groups));
        assert_eq!(order(&store), [1]);
        assert!(store.edit(2, |_| ()).is_err());
        assert!(store.remove(&[2]).is_ok());
        store
            .edit_in_memory(2, |account| account.cookie = "renewed".into())
            .unwrap();
        store.let_go(Part::Groups).unwrap();
        assert!(store.is_locked() && !store.is_held(Part::Groups));
        assert!(matches!(store.get_in_memory(2), Err(Error::Locked)));

        let again = reopen(&folder);
        for store in [store, again] {
            store.unlock(PASSWORD).unwrap();
            assert_eq!(store.get(2).unwrap().cookie, "renewed");
        }
    }

    #[test]
    fn unlocking_while_accounts_still_run_needs_the_password_too() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        store.lock(Part::App).unwrap();
        assert!(matches!(
            store.unlock("wrong one"),
            Err(Error::WrongPassword)
        ));
        assert!(store.is_locked());
        store.unlock(PASSWORD).unwrap();
        assert_eq!(order(&store), [1, 2, 3]);
    }

    #[test]
    fn an_account_added_again_while_locked_goes_back_to_its_group() {
        for running in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let store = grouped(&folder);
            store.edit(2, |it| it.description = "main".into()).unwrap();
            store.lock(Part::App).unwrap();
            if !running {
                store.let_go(Part::Groups).unwrap();
            }
            store
                .log_in(user(2, "user2"), "fresh".into(), None)
                .unwrap();
            assert_eq!(order(&store), [1, 2]);
            store.unlock(PASSWORD).unwrap();
            assert_eq!(order(&store), [1, 2, 3]);
            let account = store.get(2).unwrap();
            assert_eq!(account.cookie, "fresh");
            assert_eq!(account.group(), "Mains");
            assert_eq!(account.description, "main");
            assert!(every_file(&folder).iter().all(|it| !it.contains("fresh")));
        }
    }

    #[test]
    fn the_whole_app_can_be_locked_instead() {
        let folder = tempfile::tempdir().unwrap();
        let first = store(&folder, &[1, 2]);
        first.set_password("", Some(PASSWORD), true).unwrap();
        let store = reopen(&folder);
        assert!(matches!(store.all(), Err(Error::Locked)));
        assert!(matches!(store.edit(1, |_| ()), Err(Error::Locked)));
        assert!(matches!(store.lock_whole_app(false), Err(Error::Locked)));
        store.unlock(PASSWORD).unwrap();
        assert_eq!(order(&store), [1, 2]);
        store.lock_whole_app(false).unwrap();
        assert_eq!(order(&reopen(&folder)), [1, 2]);
    }

    #[test]
    fn changing_or_removing_the_password_needs_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        assert!(store.set_password(PASSWORD, Some("short"), true).is_err());
        assert!(matches!(
            store.set_password("nope", None, false),
            Err(Error::WrongPassword)
        ));
        store
            .set_password(PASSWORD, Some("second password"), true)
            .unwrap();
        assert!(!store.lock_view().whole_app);
        assert!(reopen(&folder).unlock(PASSWORD).is_err());
        store.lock(Part::App).unwrap();
        store.let_go(Part::Groups).unwrap();
        assert!(matches!(
            store.set_password(PASSWORD, None, false),
            Err(Error::WrongPassword)
        ));
        assert!(store.is_locked());
        store.set_password("second password", None, false).unwrap();
        let again = reopen(&folder);
        assert!(!again.lock_view().has_password);
        assert_eq!(order(&again), [1, 2, 3]);
    }

    #[test]
    fn a_lock_without_accounts_goes_away_with_the_group() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        store.move_to(&[2, 3], "Other", None).unwrap();
        assert!(store.lock_view().groups.is_empty());
        store.lock(Part::App).unwrap();
        store.let_go(Part::Groups).unwrap();
        assert_eq!(order(&store), [1, 2, 3]);
        assert!(matches!(
            store.lock_group("Other", true),
            Err(Error::Locked)
        ));
    }

    #[test]
    fn opens_what_older_versions_saved() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("nested").join("accounts.dat");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old =
            br#"[{"user_id":1,"username":"a","display_name":"A","cookie":"c","tracker_id":7}]"#;
        fs::write(&path, crate::dpapi::protect(old).unwrap()).unwrap();
        assert_eq!(order(&reopen(&folder)), [1]);

        let envelope = seal::lock(old, &Key::new(PASSWORD).unwrap()).unwrap();
        let locked = [&b"AMLOCK1\0"[..], &envelope].concat();
        fs::write(&path, crate::dpapi::protect(&locked).unwrap()).unwrap();
        let store = reopen(&folder);
        assert!(store.lock_view().whole_app && matches!(store.all(), Err(Error::Locked)));
        store.unlock(PASSWORD).unwrap();
        assert_eq!(order(&store), [1]);
        store.edit(1, |it| it.alias = "x".into()).unwrap();
        let again = reopen(&folder);
        assert!(matches!(again.all(), Err(Error::Locked)));
        again.unlock(PASSWORD).unwrap();
        assert_eq!(again.get(1).unwrap().alias, "x");
    }

    fn both(folder: &tempfile::TempDir) -> Store {
        let store = grouped(folder);
        store.lock_whole_app(true).unwrap();
        store
    }

    #[test]
    fn a_group_stays_locked_when_the_app_opens() {
        let folder = tempfile::tempdir().unwrap();
        both(&folder);
        for wait_for_running in [false, true] {
            let store = reopen(&folder);
            if wait_for_running {
                store.unlock(PASSWORD).unwrap();
                store.unlock(PASSWORD).unwrap();
                store.lock(Part::App).unwrap();
            }
            let view = store.lock_view();
            assert!(view.app_locked && view.locked && view.whole_app && view.groups.is_empty());
            assert!(matches!(store.all(), Err(Error::Locked)));
            assert!(matches!(
                store.unlock("wrong one"),
                Err(Error::WrongPassword)
            ));

            store.unlock(PASSWORD).unwrap();
            let view = store.lock_view();
            assert!(!view.app_locked && view.locked && view.whole_app);
            assert_eq!(names(&view.groups[0]), ["user2", "user3"]);
            assert_eq!(order(&store), [1]);
            store.let_go(Part::Groups).unwrap();
            assert_eq!(store.in_memory().len(), 1);
            store.edit(1, |it| it.description.push('x')).unwrap();
            assert!(matches!(store.lock_whole_app(false), Err(Error::Locked)));
            assert!(matches!(
                store.move_to(&[1], "Mains", None),
                Err(Error::GroupLocked(_))
            ));
            assert!(matches!(
                store.unlock("wrong one"),
                Err(Error::WrongPassword)
            ));
            store.unlock(PASSWORD).unwrap();
            assert_eq!(order(&store), [1, 2, 3]);
            assert_eq!(store.get(3).unwrap().cookie, "cookie-3");
        }
        let store = reopen(&folder);
        store.unlock(PASSWORD).unwrap();
        assert_eq!(store.get(1).unwrap().description, "xx");
    }

    #[test]
    fn no_file_opens_a_group_with_the_key_of_the_app() {
        let folder = tempfile::tempdir().unwrap();
        let store = both(&folder);
        store.edit(1, |it| it.alias = "x".into()).unwrap();
        for text in every_file(&folder) {
            assert!(!text.contains("cookie") && !text.contains("user") && !text.contains("Mains"));
            let outer: serde_json::Value = serde_json::from_str(&text).unwrap();
            let envelope = outer["envelope"].as_str().unwrap();
            let envelope = base64::Engine::decode(&base64::prelude::BASE64_STANDARD, envelope);
            let envelope = envelope.unwrap();
            let key = Key::of(&envelope, PASSWORD).unwrap().for_app();
            let plain = seal::unlock(&envelope, &key).unwrap();
            let plain = String::from_utf8_lossy(&plain);
            assert!(plain.contains("cookie-1") && plain.contains("user2"));
            assert!(!plain.contains("cookie-2") && !plain.contains("cookie-3"));
        }
    }

    #[test]
    fn the_app_and_its_groups_are_let_go_separately() {
        let folder = tempfile::tempdir().unwrap();
        let store = both(&folder);
        store.lock(Part::App).unwrap();
        assert_eq!(store.ids_in(Part::App), [1, 2, 3]);
        store
            .edit_in_memory(2, |it| it.cookie = "renewed-2".into())
            .unwrap();
        store.let_go(Part::Groups).unwrap();
        assert!(!store.is_held(Part::Groups) && store.is_held(Part::App));
        store
            .edit_in_memory(1, |it| it.cookie = "renewed-1".into())
            .unwrap();
        store.let_go(Part::App).unwrap();
        assert!(!store.is_held(Part::App) && store.in_memory().is_empty());
        for store in [store, reopen(&folder)] {
            store.unlock(PASSWORD).unwrap();
            assert_eq!(order(&store), [1]);
            store.unlock(PASSWORD).unwrap();
            assert_eq!(store.get(1).unwrap().cookie, "renewed-1");
            assert_eq!(store.get(2).unwrap().cookie, "renewed-2");
        }
    }

    #[test]
    fn only_the_groups_can_be_locked_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = both(&folder);
        store.lock(Part::Groups).unwrap();
        assert_eq!(order(&store), [1]);
        assert!(!store.lock_view().app_locked && store.can_lock());
        store.unlock(PASSWORD).unwrap();
        store.lock_group("Mains", false).unwrap();
        store.lock(Part::App).unwrap();
        assert!(!store.is_held(Part::Groups) && store.is_held(Part::App));
        store.let_go(Part::App).unwrap();
        store.unlock(PASSWORD).unwrap();
        assert_eq!(order(&store), [1, 2, 3]);
        assert!(!store.is_locked());
        store.lock_group("Mains", true).unwrap();
        assert!(store.lock_view().groups.len() == 1);
    }

    #[test]
    fn password_and_pin_reach_through_both_locks() {
        let folder = tempfile::tempdir().unwrap();
        let sign = |challenge: &[u8]| Ok([b"tpm", challenge].concat());
        both(&folder).use_hello(sign).unwrap();
        let store = reopen(&folder);
        store.unlock_with_hello(sign).unwrap();
        assert_eq!(order(&store), [1]);
        assert!(matches!(store.use_hello(sign), Err(Error::Locked)));
        store.unlock_with_hello(sign).unwrap();
        assert_eq!(order(&store), [1, 2, 3]);

        let store = reopen(&folder);
        assert!(matches!(
            store.set_password("wrong one", None, false),
            Err(Error::WrongPassword)
        ));
        store
            .set_password(PASSWORD, Some("second password"), false)
            .unwrap();
        let store = reopen(&folder);
        assert!(store.lock_view().app_locked && store.unlock(PASSWORD).is_err());
        store.unlock("second password").unwrap();
        assert_eq!(order(&store), [1]);
        store.set_password("second password", None, false).unwrap();
        assert_eq!(order(&reopen(&folder)), [1, 2, 3]);
    }

    #[test]
    fn a_whole_app_lock_from_before_gets_the_second_lock() {
        let folder = tempfile::tempdir().unwrap();
        grouped(&folder);
        let path = folder.path().join("nested").join("accounts.dat");
        let key = Key::new(PASSWORD).unwrap();
        let sign = |challenge: &[u8]| Ok([b"tpm", challenge].concat());
        let account = |id: u64, group: &str| {
            serde_json::json!({
                "user_id": id, "username": format!("user{id}"), "display_name": "",
                "cookie": format!("cookie-{id}"), "tracker_id": id, "group": group
            })
        };
        let secret = serde_json::json!({
            "accounts": [account(1, ""), account(2, "Mains"), account(3, "Mains")],
            "groups": ["Mains"],
            "layout": { "order": ["Mains", "Default"], "folded": [] }
        });
        let envelope = seal::lock(&serde_json::to_vec(&secret).unwrap(), &key).unwrap();
        let old = serde_json::json!({
            "accounts": [], "groups": [], "whole_app": true,
            "envelope": base64::Engine::encode(&base64::prelude::BASE64_STANDARD, envelope),
            "layout": { "order": [], "folded": [] },
            "hello": Hello::wrap(&key, sign).unwrap()
        });
        let old = crate::dpapi::protect(&serde_json::to_vec(&old).unwrap()).unwrap();
        for with_pin in [false, true] {
            fs::write(&path, &old).unwrap();
            let store = reopen(&folder);
            assert!(store.lock_view().app_locked && store.lock_view().hello);
            assert!(matches!(
                store.unlock("wrong one"),
                Err(Error::WrongPassword)
            ));
            match with_pin {
                true => store.unlock_with_hello(sign).unwrap(),
                false => store.unlock(PASSWORD).unwrap(),
            }
            assert_eq!(order(&store), [1, 2, 3]);
            let store = reopen(&folder);
            store.unlock_with_hello(sign).unwrap();
            assert_eq!(order(&store), [1]);
            assert_eq!(store.layout(), layout(&["Mains", "Default"], &[]));
            store.unlock(PASSWORD).unwrap();
            assert_eq!(store.get(2).unwrap().cookie, "cookie-2");
        }
    }

    #[test]
    fn letting_go_never_locks_what_was_just_unlocked() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        store.lock(Part::App).unwrap();
        store.unlock(PASSWORD).unwrap();
        store.let_go(Part::Groups).unwrap();
        assert!(!store.is_locked());
        assert_eq!(order(&store), [1, 2, 3]);
    }

    #[test]
    fn nothing_is_lost_when_locking_and_unlocking_race() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..40 {
                        let _ = store.lock(Part::App);
                        let _ = store.let_go(Part::Groups);
                    }
                });
            }
            scope.spawn(|| {
                for round in 0..40 {
                    let _ = store.edit_in_memory(2, |account| account.last_used = round);
                }
            });
            scope.spawn(|| {
                for _ in 0..6 {
                    store.unlock(PASSWORD).unwrap();
                }
            });
        });
        let again = reopen(&folder);
        for store in [store, again] {
            store.unlock(PASSWORD).unwrap();
            assert_eq!(order(&store), [1, 2, 3]);
            assert_eq!(store.get(3).unwrap().cookie, "cookie-3");
        }
    }

    fn layout(order: &[&str], folded: &[&str]) -> Layout {
        let names = |names: &[&str]| names.iter().map(|it| it.to_string()).collect();
        Layout {
            order: names(order),
            folded: names(folded),
        }
    }

    #[test]
    fn groups_keep_their_order_and_a_whole_app_lock_hides_it() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        let wanted = layout(&["Mains", "Default"], &["Default"]);
        store
            .set_layout(layout(&["Mains", "gone", "Default"], &["Default", "gone"]))
            .unwrap();
        assert_eq!(store.layout(), wanted);
        let again = reopen(&folder);
        assert_eq!(again.layout(), wanted);
        let turned = layout(&["Default", "Mains"], &[]);
        again.set_layout(turned.clone()).unwrap();
        again.unlock(PASSWORD).unwrap();
        assert_eq!(again.layout(), turned);

        again.lock_whole_app(true).unwrap();
        assert_eq!(again.layout(), turned);
        let locked = reopen(&folder);
        assert_eq!(locked.layout(), Layout::default());
        assert!(matches!(locked.set_layout(wanted), Err(Error::Locked)));
        assert!(every_file(&folder).iter().all(|it| !it.contains("Mains")));
        locked.unlock(PASSWORD).unwrap();
        assert_eq!(locked.layout(), turned);
    }

    #[test]
    fn a_windows_pin_opens_what_the_password_locked() {
        let folder = tempfile::tempdir().unwrap();
        let store = grouped(&folder);
        let sign = |challenge: &[u8]| Ok([b"tpm", challenge].concat());
        let other = |challenge: &[u8]| Ok([b"new", challenge].concat());
        assert!(matches!(
            store.unlock_with_hello(sign),
            Err(Error::HelloChanged)
        ));
        store.use_hello(sign).unwrap();
        for held in [true, false] {
            store.lock(Part::App).unwrap();
            if !held {
                store.let_go(Part::Groups).unwrap();
            }
            assert!(matches!(
                store.unlock_with_hello(other),
                Err(Error::HelloChanged)
            ));
            assert!(store.is_locked());
            store.unlock_with_hello(sign).unwrap();
            assert_eq!(order(&store), [1, 2, 3]);
        }
        let again = reopen(&folder);
        assert!(again.lock_view().hello && matches!(again.use_hello(sign), Err(Error::Locked)));
        again.unlock_with_hello(sign).unwrap();
        assert_eq!(again.get(2).unwrap().cookie, "cookie-2");
        again
            .set_password(PASSWORD, Some("second password"), false)
            .unwrap();
        assert!(!again.lock_view().hello);
        assert!(reopen(&folder).unlock_with_hello(sign).is_err());
    }
}
