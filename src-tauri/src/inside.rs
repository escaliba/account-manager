use std::collections::HashSet;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::hello::Hello;
use crate::seal::{self, Key};
use crate::store::Account;
use crate::vault::Stored;

type Outcome<T> = std::result::Result<T, String>;

const FIRST_LOCKED_FORMAT: &[u8] = b"AMLOCK1\0";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Named {
    pub user_id: u64,
    pub username: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub count: usize,
    #[serde(default)]
    pub accounts: Vec<Named>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub order: Vec<String>,
    pub folded: Vec<String>,
}

#[derive(Clone, Default)]
pub enum Lock {
    #[default]
    None,
    Open(Key),
    // locked for the page, but accounts that are running still need their login
    Held(Key),
    Shut {
        envelope: Vec<u8>,
        groups: Vec<Group>,
    },
}

#[derive(Clone, Default)]
pub struct Inside {
    pub accounts: Vec<Account>,
    pub locked_groups: Vec<String>,
    pub whole_app: bool,
    pub lock: Lock,
    pub layout: Layout,
    pub hello: Option<Hello>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Outer {
    accounts: Vec<Account>,
    groups: Vec<Group>,
    whole_app: bool,
    envelope: Option<String>,
    layout: Layout,
    hello: Option<Hello>,
}

#[derive(Serialize, Deserialize)]
struct Secret {
    accounts: Vec<Account>,
    groups: Vec<String>,
    #[serde(default)]
    layout: Layout,
}

impl Inside {
    pub fn is_locked(&self) -> bool {
        matches!(self.lock, Lock::Held(_) | Lock::Shut { .. })
    }

    pub fn is_secret(&self, account: &Account) -> bool {
        let has_password = !matches!(self.lock, Lock::None);
        has_password
            && (self.whole_app || self.locked_groups.iter().any(|it| it == account.group()))
    }

    pub fn readable_ids(&self) -> HashSet<u64> {
        let readable = self.accounts.iter().filter(|it| !self.is_secret(it));
        readable.map(|it| it.user_id).collect()
    }

    pub fn take_secret(&mut self) -> Vec<Account> {
        let accounts = std::mem::take(&mut self.accounts);
        let (secret, readable) = accounts.into_iter().partition(|it| self.is_secret(it));
        self.accounts = readable;
        secret
    }

    pub fn groups(&self) -> Vec<Group> {
        if let Lock::Shut { groups, .. } = &self.lock {
            return groups.clone();
        }
        let named = |name: &String| -> Vec<Named> {
            let members = self.accounts.iter().filter(|it| it.group() == name);
            members
                .map(|it| Named {
                    user_id: it.user_id,
                    username: it.username.clone(),
                })
                .collect()
        };
        self.locked_groups
            .iter()
            .map(|name| (name.clone(), named(name)))
            .map(|(name, accounts)| Group {
                name,
                count: accounts.len(),
                accounts,
            })
            .collect()
    }

    // files from before 0.7 only have the number of accounts in a locked group
    pub fn lacks_names(&self) -> bool {
        match &self.lock {
            Lock::Shut { groups, .. } => groups.iter().any(|it| it.accounts.len() < it.count),
            _ => false,
        }
    }

    pub fn tidy(&mut self) {
        let secret = self.take_secret();
        self.accounts.extend(secret);
        let accounts = &self.accounts;
        let has_accounts = |name: &String| accounts.iter().any(|it| it.group() == name);
        if !matches!(self.lock, Lock::Shut { .. }) {
            self.locked_groups.retain(has_accounts);
        }
        let locked_groups = &self.locked_groups;
        let exists = |name: &String| has_accounts(name) || locked_groups.contains(name);
        self.layout.order.retain(exists);
        self.layout.folded.retain(exists);
    }

    pub fn shut(&mut self) -> Outcome<()> {
        let (Lock::Open(key) | Lock::Held(key)) = &self.lock else {
            return Ok(());
        };
        let envelope = self.envelope(key)?;
        let groups = match self.whole_app {
            true => Vec::new(),
            false => self.groups(),
        };
        self.take_secret();
        if self.whole_app {
            self.layout = Layout::default();
        }
        self.locked_groups = groups.iter().map(|it| it.name.clone()).collect();
        self.lock = Lock::Shut { envelope, groups };
        Ok(())
    }

    pub fn open(&mut self, key: Key) -> Outcome<()> {
        if let Lock::Shut { envelope, .. } = &self.lock {
            let plain = seal::unlock(envelope, &key).ok_or("wrong key")?;
            let secret = secret(&plain)?;
            self.accounts.extend(secret.accounts);
            self.locked_groups = secret.groups;
            if self.whole_app {
                self.layout = secret.layout;
            }
        }
        self.lock = Lock::Open(key);
        Ok(())
    }

    pub fn has_doubles(&self) -> bool {
        let ids: HashSet<u64> = self.accounts.iter().map(|it| it.user_id).collect();
        ids.len() < self.accounts.len()
    }

    // an account that was added again while its group was locked goes back to its place
    pub fn merge_doubles(&mut self) {
        let mut merged: Vec<Account> = Vec::with_capacity(self.accounts.len());
        for account in self
            .take_secret()
            .into_iter()
            .chain(std::mem::take(&mut self.accounts))
        {
            match merged.iter_mut().find(|it| it.user_id == account.user_id) {
                Some(kept) => {
                    kept.username = account.username;
                    kept.display_name = account.display_name;
                    kept.cookie = account.cookie;
                    kept.tracker_id = account.tracker_id;
                    kept.last_used = kept.last_used.max(account.last_used);
                    if !account.password.is_empty() {
                        kept.password = account.password;
                    }
                }
                None => merged.push(account),
            }
        }
        self.accounts = merged;
    }

    fn envelope(&self, key: &Key) -> Outcome<Vec<u8>> {
        let secret = Secret {
            accounts: self.split().0,
            groups: self.locked_groups.clone(),
            layout: match self.whole_app {
                true => self.layout.clone(),
                false => Layout::default(),
            },
        };
        seal::lock(&json(&secret)?, key)
    }

    fn split(&self) -> (Vec<Account>, Vec<Account>) {
        let accounts = self.accounts.iter().cloned();
        accounts.partition(|it| self.is_secret(it))
    }
}

impl Stored for Inside {
    fn read(plain: &[u8]) -> Outcome<Self> {
        if let Some(envelope) = plain.strip_prefix(FIRST_LOCKED_FORMAT) {
            return Ok(Self {
                whole_app: true,
                lock: Lock::Shut {
                    envelope: envelope.to_vec(),
                    groups: Vec::new(),
                },
                ..Self::default()
            });
        }
        if plain.starts_with(b"[") {
            return Ok(Self {
                accounts: from_json(plain)?,
                ..Self::default()
            });
        }
        let outer: Outer = from_json(plain)?;
        let lock = match outer.envelope {
            None => Lock::None,
            Some(text) => Lock::Shut {
                envelope: BASE64_STANDARD
                    .decode(text)
                    .map_err(|error| error.to_string())?,
                groups: outer.groups.clone(),
            },
        };
        Ok(Self {
            accounts: outer.accounts,
            locked_groups: outer.groups.into_iter().map(|it| it.name).collect(),
            whole_app: outer.whole_app,
            lock,
            layout: outer.layout,
            hello: outer.hello,
        })
    }

    fn write(&self) -> Outcome<Zeroizing<Vec<u8>>> {
        let envelope = match &self.lock {
            Lock::None => None,
            Lock::Open(key) | Lock::Held(key) => Some(self.envelope(key)?),
            Lock::Shut { envelope, .. } => Some(envelope.clone()),
        };
        json(&Outer {
            accounts: self.split().1,
            groups: match self.whole_app {
                true => Vec::new(),
                false => self.groups(),
            },
            whole_app: self.whole_app,
            layout: match self.whole_app {
                true => Layout::default(),
                false => self.layout.clone(),
            },
            hello: self.hello.clone(),
            envelope: envelope.map(|envelope| BASE64_STANDARD.encode(envelope)),
        })
    }
}

fn secret(plain: &[u8]) -> Outcome<Secret> {
    if plain.starts_with(b"[") {
        return Ok(Secret {
            accounts: from_json(plain)?,
            groups: Vec::new(),
            layout: Layout::default(),
        });
    }
    from_json(plain)
}

fn json(value: &impl Serialize) -> Outcome<Zeroizing<Vec<u8>>> {
    let plain = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    Ok(Zeroizing::new(plain))
}

fn from_json<T: serde::de::DeserializeOwned>(plain: &[u8]) -> Outcome<T> {
    serde_json::from_slice(plain).map_err(|error| error.to_string())
}
