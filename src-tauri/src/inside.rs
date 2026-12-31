use std::collections::{HashMap, HashSet};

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
    #[serde(default)]
    pub tracker_id: u64,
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
pub enum Lock<S> {
    #[default]
    None,
    Open(Key),
    // locked for the page, but accounts that are running still need their login
    Held(Key),
    Shut(S),
}

impl<S> Lock<S> {
    pub fn is_locked(&self) -> bool {
        matches!(self, Self::Held(_) | Self::Shut(_))
    }

    pub fn hold(&mut self) {
        *self = match std::mem::take(self) {
            Self::Open(key) => Self::Held(key),
            lock => lock,
        };
    }
}

#[derive(Clone, Default)]
pub struct Sealed {
    pub envelope: Vec<u8>,
    pub groups: Vec<Group>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Groups,
    App,
}

pub enum Opened {
    WrongKey,
    Good,
    // saved by an older version, so it should be saved again
    Outdated,
}

// `lock` is always locked while `app` is, so asking for `lock` is enough to know if something is hidden
#[derive(Clone, Default)]
pub struct Inside {
    pub accounts: Vec<Account>,
    pub locked_groups: Vec<String>,
    pub app: Lock<Vec<u8>>,
    pub lock: Lock<Sealed>,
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
    pub fn whole_app(&self) -> bool {
        !matches!(self.app, Lock::None)
    }

    pub fn is_secret(&self, account: &Account) -> bool {
        let has_password = !matches!(self.lock, Lock::None);
        has_password && self.locked_groups.iter().any(|it| it == account.group())
    }

    pub fn is_held(&self, part: Part) -> bool {
        match part {
            Part::App => matches!(self.app, Lock::Held(_)),
            Part::Groups => {
                let has_groups = !self.whole_app() || !self.locked_groups.is_empty();
                has_groups && matches!(self.lock, Lock::Held(_))
            }
        }
    }

    pub fn ids_in(&self, part: Part) -> Vec<u64> {
        let all = part == Part::App && self.whole_app();
        let inside = self.accounts.iter().filter(|it| all || self.is_secret(it));
        inside.map(|it| it.user_id).collect()
    }

    pub fn depths(&self) -> HashMap<u64, u8> {
        let mut depths = HashMap::new();
        for account in &self.accounts {
            let depth = u8::from(self.whole_app()) + 2 * u8::from(self.is_secret(account));
            let least = depths.entry(account.user_id).or_insert(depth);
            *least = depth.min(*least);
        }
        depths
    }

    pub fn take_secret(&mut self) -> Vec<Account> {
        let accounts = std::mem::take(&mut self.accounts);
        let (secret, readable) = accounts.into_iter().partition(|it| self.is_secret(it));
        self.accounts = readable;
        secret
    }

    pub fn groups(&self) -> Vec<Group> {
        if let Lock::Shut(sealed) = &self.lock {
            return sealed.groups.clone();
        }
        let named = |name: &String| -> Vec<Named> {
            let members = self.accounts.iter().filter(|it| it.group() == name);
            members
                .map(|it| Named {
                    user_id: it.user_id,
                    username: it.username.clone(),
                    tracker_id: it.tracker_id,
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

    pub fn tidy(&mut self) {
        let secret = self.take_secret();
        self.accounts.extend(secret);
        let accounts = &self.accounts;
        let has_accounts = |name: &String| accounts.iter().any(|it| it.group() == name);
        if !matches!(self.lock, Lock::Shut(_)) {
            self.locked_groups.retain(has_accounts);
        }
        let locked_groups = &self.locked_groups;
        let exists = |name: &String| has_accounts(name) || locked_groups.contains(name);
        self.layout.order.retain(exists);
        self.layout.folded.retain(exists);
    }

    pub fn let_go(&mut self, part: Part) -> Outcome<()> {
        if !self.is_held(part) {
            return Ok(());
        }
        match (part, &self.app, &self.lock) {
            (Part::Groups, _, Lock::Held(key)) => {
                let sealed = Sealed {
                    envelope: self.sealed_groups(key)?,
                    groups: self.groups(),
                };
                self.take_secret();
                self.lock = Lock::Shut(sealed);
            }
            (Part::App, Lock::Held(key), _) => {
                *self = Self::behind(self.sealed_app(key)?, self.hello.clone());
            }
            _ => (),
        }
        Ok(())
    }

    pub fn open(&mut self, key: Key) -> Outcome<Opened> {
        match self.app.is_locked() {
            true => self.open_app(key),
            false => self.open_groups(key),
        }
    }

    fn open_app(&mut self, key: Key) -> Outcome<Opened> {
        let own = key.for_app();
        let mut opened = Opened::Good;
        match &self.app {
            Lock::Held(held) if held.is(&own) => {
                if self.locked_groups.is_empty() {
                    self.lock = Lock::Open(key);
                }
            }
            Lock::Shut(envelope) => {
                let inside = if let Some(plain) = seal::unlock(envelope, &own) {
                    Self::from_outer(from_json(&plain)?)?
                } else if let Some(plain) = seal::unlock(envelope, &key) {
                    opened = Opened::Outdated;
                    let secret = secret(&plain)?;
                    Self {
                        accounts: secret.accounts,
                        locked_groups: secret.groups,
                        layout: secret.layout,
                        ..Self::default()
                    }
                } else {
                    return Ok(Opened::WrongKey);
                };
                self.accounts = inside.accounts;
                self.locked_groups = inside.locked_groups;
                self.layout = inside.layout;
                self.lock = match inside.lock {
                    Lock::None => Lock::Open(key),
                    lock => lock,
                };
            }
            _ => return Ok(Opened::WrongKey),
        }
        self.app = Lock::Open(own);
        Ok(opened)
    }

    fn open_groups(&mut self, key: Key) -> Outcome<Opened> {
        let mut opened = Opened::Good;
        match &self.lock {
            Lock::None | Lock::Open(_) => return Ok(opened),
            Lock::Held(held) if held.is(&key) => (),
            Lock::Held(_) => return Ok(Opened::WrongKey),
            Lock::Shut(sealed) => {
                let Some(plain) = seal::unlock(&sealed.envelope, &key) else {
                    return Ok(Opened::WrongKey);
                };
                // before 0.7 only the number of accounts was saved, before 0.9 no tracker
                let lacks = |it: &Group| {
                    it.accounts.len() < it.count || it.accounts.iter().any(|it| it.tracker_id == 0)
                };
                if sealed.groups.iter().any(lacks) {
                    opened = Opened::Outdated;
                }
                let secret = secret(&plain)?;
                self.accounts.extend(secret.accounts);
                self.locked_groups = secret.groups;
            }
        }
        self.lock = Lock::Open(key);
        Ok(opened)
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

    fn sealed_groups(&self, key: &Key) -> Outcome<Vec<u8>> {
        let secret = Secret {
            accounts: self.split().0,
            groups: self.locked_groups.clone(),
            layout: Layout::default(),
        };
        seal::lock(&json(&secret)?, key)
    }

    fn sealed_app(&self, key: &Key) -> Outcome<Vec<u8>> {
        seal::lock(&json(&self.to_outer()?)?, key)
    }

    fn to_outer(&self) -> Outcome<Outer> {
        let envelope = match &self.lock {
            Lock::None => None,
            _ if self.whole_app() && self.locked_groups.is_empty() => None,
            Lock::Open(key) | Lock::Held(key) => Some(self.sealed_groups(key)?),
            Lock::Shut(sealed) => Some(sealed.envelope.clone()),
        };
        Ok(Outer {
            accounts: self.split().1,
            groups: self.groups(),
            envelope: envelope.map(|envelope| BASE64_STANDARD.encode(envelope)),
            layout: self.layout.clone(),
            ..Outer::default()
        })
    }

    fn from_outer(outer: Outer) -> Outcome<Self> {
        let lock = match outer.envelope {
            None => Lock::None,
            Some(text) => Lock::Shut(Sealed {
                envelope: decoded(&text)?,
                groups: outer.groups.clone(),
            }),
        };
        Ok(Self {
            accounts: outer.accounts,
            locked_groups: outer.groups.into_iter().map(|it| it.name).collect(),
            lock,
            layout: outer.layout,
            hello: outer.hello,
            ..Self::default()
        })
    }

    fn behind(envelope: Vec<u8>, hello: Option<Hello>) -> Self {
        Self {
            app: Lock::Shut(envelope),
            lock: Lock::Shut(Sealed::default()),
            hello,
            ..Self::default()
        }
    }

    fn split(&self) -> (Vec<Account>, Vec<Account>) {
        let accounts = self.accounts.iter().cloned();
        accounts.partition(|it| self.is_secret(it))
    }
}

impl Stored for Inside {
    fn read(plain: &[u8]) -> Outcome<Self> {
        if let Some(envelope) = plain.strip_prefix(FIRST_LOCKED_FORMAT) {
            return Ok(Self::behind(envelope.to_vec(), None));
        }
        if plain.starts_with(b"[") {
            return Ok(Self {
                accounts: from_json(plain)?,
                ..Self::default()
            });
        }
        let outer: Outer = from_json(plain)?;
        match &outer.envelope {
            Some(text) if outer.whole_app => Ok(Self::behind(decoded(text)?, outer.hello)),
            _ => Self::from_outer(outer),
        }
    }

    fn write(&self) -> Outcome<Zeroizing<Vec<u8>>> {
        let envelope = match &self.app {
            Lock::None => {
                let hello = self.hello.clone();
                return json(&Outer {
                    hello,
                    ..self.to_outer()?
                });
            }
            Lock::Open(key) | Lock::Held(key) => self.sealed_app(key)?,
            Lock::Shut(envelope) => envelope.clone(),
        };
        json(&Outer {
            whole_app: true,
            envelope: Some(BASE64_STANDARD.encode(envelope)),
            hello: self.hello.clone(),
            ..Outer::default()
        })
    }
}

fn decoded(text: &str) -> Outcome<Vec<u8>> {
    BASE64_STANDARD
        .decode(text)
        .map_err(|error| error.to_string())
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
