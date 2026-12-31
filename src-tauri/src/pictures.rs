use std::collections::HashMap;
use std::path::PathBuf;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;

use crate::error::Result;
use crate::roblox::Roblox;
use crate::vault::Vault;

#[derive(Clone, Copy)]
pub enum Kind {
    Avatar,
    Game,
}

impl Kind {
    fn key(self, id: u64) -> String {
        match self {
            Self::Avatar => format!("avatar-{id}"),
            Self::Game => format!("game-{id}"),
        }
    }

    fn id(self, key: &str) -> Option<u64> {
        let (kind, id) = key.split_once('-')?;
        let ours = match self {
            Self::Avatar => "avatar",
            Self::Game => "game",
        };
        (kind == ours).then(|| id.parse().ok())?
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Picture {
    address: String,
    data: String,
}

pub struct Pictures(Vault<HashMap<String, Picture>>);

impl Pictures {
    pub fn open(path: PathBuf) -> Self {
        Self(Vault::open(path, 0))
    }

    pub fn saved(&self, kind: Kind) -> HashMap<u64, String> {
        let pictures = self.0.look(|saved| {
            let pictures = saved.iter();
            pictures
                .filter_map(|(key, picture)| Some((kind.id(key)?, picture.data.clone())))
                .collect()
        });
        pictures.unwrap_or_default()
    }

    pub async fn refresh(
        &self,
        roblox: &Roblox,
        kind: Kind,
        current: HashMap<u64, String>,
    ) -> Result<HashMap<u64, String>> {
        let saved = self.0.get().unwrap_or_default();
        let mut downloads = JoinSet::new();
        for (id, address) in current {
            let key = kind.key(id);
            if saved.get(&key).is_none_or(|known| known.address != address) {
                let picture = roblox.picture(address.clone());
                downloads.spawn(async move { Some((key, address, picture.await?)) });
            }
        }
        let fresh: Vec<(String, Picture)> = downloads
            .join_all()
            .await
            .into_iter()
            .flatten()
            .map(|(key, address, png)| {
                let data = format!("data:image/png;base64,{}", BASE64_STANDARD.encode(png));
                (key, Picture { address, data })
            })
            .collect();
        if !fresh.is_empty() {
            self.0.edit(|saved| saved.extend(fresh))?;
        }
        Ok(self.saved(kind))
    }

    pub fn forget(&self, kind: Kind, ids: &[u64]) -> Result<()> {
        self.0.edit(|saved| {
            for id in ids {
                saved.remove(&kind.key(*id));
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "talks to Roblox"]
    async fn live_pictures_are_kept_and_only_changed_ones_are_fetched() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("pictures.dat");
        let roblox = Roblox::new().unwrap();
        let addresses = roblox.avatars(&[1, 156]).await.unwrap();
        let first = Pictures::open(path.clone());
        let shown = first
            .refresh(&roblox, Kind::Avatar, addresses.clone())
            .await
            .unwrap();
        assert!(shown[&1].starts_with("data:image/png;base64,iVBOR"));

        let again = Pictures::open(path);
        assert_eq!(again.saved(Kind::Avatar), shown);
        assert!(again.saved(Kind::Game).is_empty());
        let mut changed = addresses;
        changed.insert(1, "https://not-roblox.example/x.png".into());
        let kept = again.refresh(&roblox, Kind::Avatar, changed).await.unwrap();
        assert_eq!(kept, shown);
        again.forget(Kind::Avatar, &[1]).unwrap();
        assert_eq!(again.saved(Kind::Avatar).len(), 1);
    }
}
