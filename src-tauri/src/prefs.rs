use std::collections::HashSet;
use std::path::PathBuf;

use rand::distr::{Alphanumeric, SampleString};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::launch::Extra;
use crate::shape::Shape;
use crate::target::{Destination, Target, parse_place};
use crate::theme::Looks;
use crate::vault::Vault;

const MOST_RECENT: usize = 10;
const DAYS_KEPT: usize = 7;
const LONGEST_ARGUMENTS: usize = 500;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub multi: bool,
    pub close_old: bool,
    pub rejoin: bool,
    pub name_windows: bool,
    pub save_passwords: bool,
    pub auto_lock: bool,
    pub auto_lock_after: u16,
    pub async_launch: bool,
    pub delay: u16,
    pub limit_fps: bool,
    pub fps: u16,
    pub api: bool,
    pub api_port: u16,
    pub api_password: String,
    pub api_accounts: bool,
    pub api_launch: bool,
    pub api_edit: bool,
    pub launch_arguments: String,
    pub debug: bool,
    pub auto_update: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            multi: true,
            close_old: true,
            rejoin: false,
            name_windows: true,
            save_passwords: true,
            auto_lock: true,
            auto_lock_after: 5,
            async_launch: true,
            delay: 8,
            limit_fps: false,
            fps: 240,
            api: false,
            api_port: 7963,
            api_password: String::new(),
            api_accounts: true,
            api_launch: true,
            api_edit: false,
            launch_arguments: String::new(),
            debug: false,
            auto_update: true,
        }
    }
}

impl Settings {
    fn checked(mut self) -> Result<Self> {
        if !(1..=120).contains(&self.delay) {
            return Err(Error::BadSetting("Delay goes from 1 to 120"));
        }
        if !(1..=999).contains(&self.auto_lock_after) {
            return Err(Error::BadSetting("Minutes go from 1 to 999"));
        }
        if !(1..=999).contains(&self.fps) {
            return Err(Error::BadSetting("FPS goes from 1 to 999"));
        }
        if self.api_port < 1024 {
            return Err(Error::BadSetting("Port goes from 1024 to 65535"));
        }
        if self.launch_arguments.len() > LONGEST_ARGUMENTS {
            return Err(Error::BadSetting("Those launch arguments are too long"));
        }
        Extra::read(&self.launch_arguments)?;
        if self.api_password.is_empty() {
            self.api_password = Alphanumeric.sample_string(&mut rand::rng(), 20);
        }
        let usable = self.api_password.bytes().all(|it| it.is_ascii_graphic());
        if self.api_password.len() < 6 || !usable {
            return Err(Error::BadSetting("Password needs 6 or more letters"));
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub text: String,
    pub place_id: Option<u64>,
    pub universe_id: Option<u64>,
    pub name: Option<String>,
    pub label: Option<String>,
    pub private: bool,
}

impl Game {
    pub fn describe(text: &str) -> Result<Self> {
        let text = text.trim().to_owned();
        Ok(match parse_place(&text)? {
            Destination::Ready(Target::Place { place_id, .. }) => Self {
                text: place_id.to_string(),
                place_id: Some(place_id),
                ..Self::default()
            },
            Destination::Ready(Target::Private { place_id, .. }) => Self {
                text,
                place_id: Some(place_id),
                private: true,
                ..Self::default()
            },
            Destination::Ready(Target::User(_)) => return Err(Error::BadPlace),
            Destination::Shared { .. } => Self {
                text,
                private: true,
                ..Self::default()
            },
        })
    }

    pub fn title(&self) -> String {
        match (&self.label, &self.name, self.place_id) {
            (Some(title), _, _) | (None, Some(title), _) => title.clone(),
            (None, None, Some(place_id)) => format!("Place {place_id}"),
            (None, None, None) => "Private server".into(),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub settings: Settings,
    pub favorites: Vec<Game>,
    pub recent: Vec<Game>,
    pub window: Option<Shape>,
    pub looks: Looks,
    pub version: String,
}

impl Saved {
    pub fn find(&self, text: &str) -> Option<&Game> {
        self.favorites
            .iter()
            .chain(&self.recent)
            .find(|game| game.text == text)
    }

    pub fn unique(&self) -> Vec<Game> {
        let mut seen = HashSet::new();
        self.favorites
            .iter()
            .chain(&self.recent)
            .filter(|game| seen.insert(&game.text))
            .cloned()
            .collect()
    }
}

pub struct Prefs(Vault<Saved>);

impl Prefs {
    pub fn open(path: PathBuf) -> Self {
        Self(Vault::open(path, DAYS_KEPT))
    }

    pub fn restored(&self) -> bool {
        self.0.restored()
    }

    pub fn keep_before_update(&self, version: &str) -> Result<()> {
        self.0.keep_before_update(version)
    }

    pub fn is_updated_to(&self, version: &str) -> bool {
        let before = self.0.look(|saved| saved.version.clone());
        let before = before.unwrap_or_default();
        if before != version {
            let _ = self.0.edit(|saved| saved.version = version.to_owned());
        }
        !before.is_empty() && before != version
    }

    pub fn get(&self) -> Result<Saved> {
        self.0.get()
    }

    pub fn settings(&self) -> Settings {
        let settings = self.0.look(|saved| saved.settings.clone());
        settings.unwrap_or_default()
    }

    pub fn save_settings(&self, settings: Settings) -> Result<Settings> {
        let settings = settings.checked()?;
        self.0.edit(|saved| saved.settings = settings.clone())?;
        Ok(settings)
    }

    pub fn window(&self) -> Option<Shape> {
        self.0.look(|saved| saved.window).ok().flatten()
    }

    pub fn save_window(&self, shape: Shape) -> Result<()> {
        if self.window() == Some(shape) {
            return Ok(());
        }
        self.0.edit(|saved| saved.window = Some(shape))
    }

    pub fn looks(&self) -> Looks {
        self.0.look(|saved| saved.looks.clone()).unwrap_or_default()
    }

    pub fn save_looks(&self, looks: Looks) -> Result<()> {
        self.0.edit(|saved| saved.looks = looks)
    }

    pub fn bring_in(&self, other: Saved, everything: bool) -> Result<()> {
        let (settings, looks) = (other.settings.checked()?, other.looks.checked()?);
        self.0.edit(|saved| {
            for game in other.favorites {
                if saved.favorites.iter().all(|it| it.text != game.text) {
                    saved.favorites.push(game);
                }
            }
            saved.looks.add(looks.own);
            if everything {
                // a file from someone else mustn't open the API or change how Roblox starts
                let own = std::mem::take(&mut saved.settings);
                saved.settings = Settings {
                    api: own.api,
                    api_password: own.api_password,
                    launch_arguments: own.launch_arguments,
                    ..settings
                };
                saved.recent = other.recent;
                saved.looks.chosen = looks.chosen;
                saved.looks.ground = looks.ground;
                saved.looks.title = looks.title;
                saved.looks.size = looks.size;
            }
        })
    }

    pub fn add_favorite(&self, text: &str) -> Result<()> {
        let game = Game::describe(text)?;
        self.0.edit(|saved| {
            let known = saved.find(&game.text).cloned();
            if saved.favorites.iter().all(|it| it.text != game.text) {
                saved.favorites.push(known.unwrap_or(game));
            }
        })
    }

    pub fn rename_favorite(&self, text: &str, label: &str) -> Result<Option<String>> {
        let label = label.trim();
        self.0.edit(|saved| {
            let game = saved.favorites.iter_mut().find(|it| it.text == text)?;
            let label = (!label.is_empty()).then(|| label.to_owned());
            std::mem::replace(&mut game.label, label)
        })
    }

    pub fn remove_favorite(&self, text: &str) -> Result<()> {
        self.0
            .edit(|saved| saved.favorites.retain(|game| game.text != text))
    }

    pub fn remember(&self, text: &str) -> Result<()> {
        let game = Game::describe(text)?;
        self.0.edit(|saved| {
            let known = saved.find(&game.text).cloned();
            saved.recent.retain(|it| it.text != game.text);
            let game = Game {
                label: None,
                ..known.unwrap_or(game)
            };
            saved.recent.insert(0, game);
            saved.recent.truncate(MOST_RECENT);
        })
    }

    pub fn fill(&self, found: &[Game]) -> Result<()> {
        let facts = |it: &Game| (it.place_id, it.universe_id, it.name.clone());
        let news = |game: &Game| {
            let found = found.iter().find(|it| it.text == game.text)?;
            (facts(found) != facts(game)).then(|| facts(found))
        };
        let is_known = |saved: &Saved| {
            let mut games = saved.favorites.iter().chain(&saved.recent);
            games.all(|game| news(game).is_none())
        };
        if self.0.look(is_known)? {
            return Ok(());
        }
        self.0.edit(|saved| {
            for game in saved.favorites.iter_mut().chain(&mut saved.recent) {
                if let Some(news) = news(game) {
                    (game.place_id, game.universe_id, game.name) = news;
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://www.roblox.com/games/1818/x?privateServerLinkCode=77";
    const SHARE: &str = "https://www.roblox.com/share?code=abc&type=Server";

    fn prefs(folder: &tempfile::TempDir) -> Prefs {
        Prefs::open(folder.path().join("settings.dat"))
    }

    #[test]
    fn favorites_are_saved_before_their_names_are_known() {
        let folder = tempfile::tempdir().unwrap();
        let first = prefs(&folder);
        for text in ["1818", "https://www.roblox.com/games/1818/x", LINK, SHARE] {
            first.add_favorite(text).unwrap();
        }
        assert!(first.add_favorite("nonsense").is_err());
        let titles: Vec<String> = prefs(&folder)
            .get()
            .unwrap()
            .favorites
            .iter()
            .map(Game::title)
            .collect();
        assert_eq!(titles, ["Place 1818", "Place 1818", "Private server"]);
    }

    #[test]
    fn names_and_labels_stick() {
        let folder = tempfile::tempdir().unwrap();
        let prefs = prefs(&folder);
        prefs.add_favorite(LINK).unwrap();
        prefs.remember(LINK).unwrap();
        assert_eq!(prefs.rename_favorite(LINK, " Dungeon ").unwrap(), None);
        let mut found = prefs.get().unwrap().unique();
        assert_eq!(found.len(), 1);
        found[0].name = Some("Crossroads".into());
        prefs.fill(&found).unwrap();
        let saved = prefs.get().unwrap();
        assert_eq!(saved.favorites[0].title(), "Dungeon");
        assert_eq!(saved.recent[0].title(), "Crossroads");
        let before = prefs.rename_favorite(LINK, "").unwrap();
        assert_eq!(before.as_deref(), Some("Dungeon"));
        assert_eq!(prefs.get().unwrap().favorites[0].title(), "Crossroads");
        prefs.remove_favorite(LINK).unwrap();
        assert!(prefs.get().unwrap().favorites.is_empty());
    }

    #[test]
    fn recent_games_keep_the_newest_first() {
        let folder = tempfile::tempdir().unwrap();
        let prefs = prefs(&folder);
        for place in 1..=12 {
            prefs.remember(&place.to_string()).unwrap();
        }
        prefs.remember("5").unwrap();
        let recent = prefs.get().unwrap().recent;
        assert_eq!(recent.len(), MOST_RECENT);
        assert_eq!(recent[0].text, "5");
        assert_eq!(recent[1].text, "12");
    }

    #[test]
    fn settings_are_checked_and_get_a_password() {
        let folder = tempfile::tempdir().unwrap();
        let prefs = prefs(&folder);
        let saved = prefs.save_settings(Settings::default()).unwrap();
        assert_eq!(saved.api_password.len(), 20);
        for wrong in [
            Settings {
                delay: 0,
                ..saved.clone()
            },
            Settings {
                fps: 0,
                ..saved.clone()
            },
            Settings {
                auto_lock_after: 0,
                ..saved.clone()
            },
            Settings {
                api_port: 80,
                ..saved.clone()
            },
            Settings {
                api_password: "short".into(),
                ..saved.clone()
            },
        ] {
            assert!(prefs.save_settings(wrong).is_err());
        }
        assert_eq!(prefs.settings().api_password, saved.api_password);
    }

    #[test]
    fn known_game_names_are_not_written_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.dat");
        let prefs = Prefs::open(path.clone());
        prefs.add_favorite("1818").unwrap();
        let mut games = prefs.get().unwrap().unique();
        games[0].name = Some("Crossroads".into());
        prefs.fill(&games).unwrap();
        let before = std::fs::read(&path).unwrap();
        prefs.fill(&games).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let saved = prefs.get().unwrap();
        assert_eq!(saved.favorites[0].name.as_deref(), Some("Crossroads"));
    }

    #[test]
    fn a_backup_cannot_open_the_api() {
        let folder = tempfile::tempdir().unwrap();
        let prefs = Prefs::open(folder.path().join("settings.dat"));
        let own = prefs.settings().api_password;
        let mut other = Saved::default();
        other.settings.api = true;
        other.settings.api_password = "known-to-them".into();
        other.settings.launch_arguments = "channel:zlive".into();
        other.settings.fps = 77;
        prefs.bring_in(other, true).unwrap();
        let now = prefs.settings();
        assert_eq!((now.api, now.api_password, now.fps), (false, own, 77));
        assert_eq!(now.launch_arguments, "");
    }
}
