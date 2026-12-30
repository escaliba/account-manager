use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::roblox::User;
use crate::vault::Vault;

const DAYS_KEPT: usize = 7;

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
    pub fn group(&self) -> &str {
        match self.group.as_str() {
            "" => DEFAULT_GROUP,
            group => group,
        }
    }
}

pub struct Store(Vault<Vec<Account>>);

impl Store {
    pub fn open(path: PathBuf) -> Self {
        Self(Vault::open(path, DAYS_KEPT))
    }

    pub fn vault(&self) -> &Vault<Vec<Account>> {
        &self.0
    }

    pub fn all(&self) -> Result<Vec<Account>> {
        self.0.get()
    }

    pub fn get(&self, user_id: u64) -> Result<Account> {
        self.find(|account| account.user_id == user_id)
    }

    pub fn find(&self, wanted: impl Fn(&Account) -> bool) -> Result<Account> {
        self.0
            .get()?
            .into_iter()
            .find(wanted)
            .ok_or(Error::UnknownAccount)
    }

    pub fn log_in(&self, user: User, cookie: String, password: Option<String>) -> Result<Account> {
        self.0.change(|accounts| {
            let place = accounts
                .iter()
                .position(|saved| saved.user_id == user.id)
                .unwrap_or_else(|| {
                    accounts.push(Account {
                        user_id: user.id,
                        tracker_id: rand::random_range(100_000_000_000..1_000_000_000_000),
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
            saved.clone()
        })
    }

    pub fn edit(&self, user_id: u64, edit: impl FnOnce(&mut Account)) -> Result<()> {
        self.0.change(|accounts| {
            accounts
                .iter_mut()
                .find(|saved| saved.user_id == user_id)
                .map(edit)
                .ok_or(Error::UnknownAccount)
        })?
    }

    pub fn move_to(&self, user_ids: &[u64], group: &str, before: Option<u64>) -> Result<()> {
        let group = match group.trim() {
            DEFAULT_GROUP => "",
            group => group,
        };
        self.0.change(|accounts| {
            for account in accounts.iter_mut() {
                if user_ids.contains(&account.user_id) {
                    account.group = group.to_owned();
                }
            }
            let Some(before) = before.filter(|id| !user_ids.contains(id)) else {
                return;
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
        })
    }

    pub fn remove(&self, user_ids: &[u64]) -> Result<()> {
        self.0
            .change(|accounts| accounts.retain(|account| !user_ids.contains(&account.user_id)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
