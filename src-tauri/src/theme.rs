use serde::{Deserialize, Serialize};
use tauri::window::Color;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::error::{Error, Result};

const MOST_THEMES: usize = 50;
const LONGEST_NAME: usize = 40;
const ROUNDEST: u8 = 12;
const SIZES: [u16; 4] = [90, 100, 110, 125];
const USUAL_SIZE: u16 = 100;
const HIGHLIGHT: &str = "#0078d7";

pub fn windows_is_light() -> bool {
    let mut light = 0u32;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        )
    };
    read.is_ok() && light == 1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    pub window: String,
    pub list: String,
    pub fields: String,
    pub buttons: String,
    pub text: String,
    pub dim: String,
    pub lines: String,
    pub accent: String,
    pub radius: u8,
    pub classic: bool,
    pub boxed: bool,
    pub font: String,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            window: "#0b0b0c".into(),
            list: "#070708".into(),
            fields: "#070708".into(),
            buttons: "#101012".into(),
            text: "#dcdce0".into(),
            dim: "#9c9ca4".into(),
            lines: "#1f1f20".into(),
            accent: "#dcdce0".into(),
            radius: 3,
            classic: false,
            boxed: false,
            font: "Segoe UI".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Looks {
    pub chosen: String,
    pub ground: String,
    pub own: Vec<Theme>,
    pub title: String,
    pub size: u16,
}

impl Default for Looks {
    fn default() -> Self {
        Self {
            chosen: String::new(),
            ground: String::new(),
            own: Vec::new(),
            title: String::new(),
            size: USUAL_SIZE,
        }
    }
}

impl Looks {
    pub fn for_new(light: bool) -> Self {
        let (chosen, ground) = match light {
            true => ("clumsy", "#f0f0f0"),
            false => ("ram", "#292929"),
        };
        Self {
            chosen: chosen.into(),
            ground: ground.into(),
            ..Self::default()
        }
    }

    pub fn checked(mut self) -> Result<Self> {
        if self.own.len() > MOST_THEMES {
            return Err(Error::BadSetting("50 themes is the most"));
        }
        let own = self.own.into_iter().map(Theme::checked);
        self.own = own.collect::<Result<_>>()?;
        let title = self.title.trim().chars().filter(|it| !it.is_control());
        self.title = title.take(LONGEST_NAME).collect();
        if !SIZES.contains(&self.size) {
            self.size = USUAL_SIZE;
        }
        Ok(self)
    }

    pub fn scale(&self) -> f64 {
        f64::from(self.size) / f64::from(USUAL_SIZE)
    }

    pub fn add(&mut self, themes: Vec<Theme>) {
        for theme in themes {
            let is_new = self.own.iter().all(|it| it.id != theme.id);
            if is_new && self.own.len() < MOST_THEMES {
                self.own.push(theme);
            }
        }
    }

    pub fn ground(&self) -> Option<Color> {
        let [red, green, blue] = parts(&self.ground)?;
        Some(Color(red, green, blue, u8::MAX))
    }
}

impl Theme {
    fn checked(mut self) -> Result<Self> {
        let name: String = self.name.trim().chars().take(LONGEST_NAME).collect();
        self.name = match name.is_empty() {
            true => "My theme".into(),
            false => name,
        };
        self.radius = self.radius.min(ROUNDEST);
        let colors = [
            &self.window,
            &self.list,
            &self.fields,
            &self.buttons,
            &self.text,
            &self.dim,
            &self.lines,
            &self.accent,
        ];
        let is_plain = |it: &str| it.len() <= LONGEST_NAME && !it.contains(char::is_control);
        if colors.iter().any(|it| parts(it).is_none()) || !is_plain(&self.font) {
            return Err(Error::BadTheme);
        }
        Ok(self)
    }

    pub fn write(&self) -> Result<String> {
        let shared = Self {
            id: String::new(),
            ..self.clone()
        };
        serde_json::to_string(&shared.checked()?).map_err(|_| Error::BadTheme)
    }

    pub fn read(text: &str) -> Result<Self> {
        if let Some(theme) = Self::from_ram(text) {
            return theme.checked();
        }
        let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) else {
            return Err(Error::NoTheme);
        };
        let json = text.get(start..=end).ok_or(Error::NoTheme)?;
        let found: serde_json::Value = serde_json::from_str(json).map_err(|_| Error::NoTheme)?;
        if found.get("window").is_none() || found.get("text").is_none() {
            return Err(Error::NoTheme);
        }
        let theme: Self = serde_json::from_value(found).map_err(|_| Error::BadTheme)?;
        let theme = theme.checked()?;
        Ok(Self {
            id: String::new(),
            ..theme
        })
    }

    fn from_ram(text: &str) -> Option<Self> {
        let pairs = text.lines().filter_map(|line| line.split_once('='));
        let pairs: Vec<(&str, &str)> = pairs.map(|(key, it)| (key.trim(), it.trim())).collect();
        let find = |key: &str| pairs.iter().find(|it| it.0 == key).map(|it| it.1);
        find("FormsBG").or(find("AccountsBG"))?;
        // without a color RAM shows the one Windows uses
        let color = |key: &str, usual: &str| match find(key) {
            Some(it) if parts(it).is_some() => it.to_ascii_lowercase(),
            _ => usual.to_owned(),
        };
        let (window, text) = (color("FormsBG", "#f0f0f0"), color("FormsFG", "#000000"));
        Some(Self {
            name: "RAM theme".into(),
            list: color("AccountsBG", "#f0f0f0"),
            fields: color("TextBoxesBG", "#f0f0f0"),
            buttons: color("ButtonsBG", "#f0f0f0"),
            dim: between(&text, &window)?,
            lines: color("TextBoxesBC", "#7a7a7a"),
            accent: HIGHLIGHT.into(),
            radius: 0,
            classic: find("ButtonStyle") != Some("Flat"),
            font: "Microsoft Sans Serif".into(),
            window,
            text,
            ..Self::default()
        })
    }
}

fn parts(color: &str) -> Option<[u8; 3]> {
    let digits = color.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|it| it.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([red, green, blue])
}

fn between(text: &str, back: &str) -> Option<String> {
    let (text, back) = (parts(text)?, parts(back)?);
    let mix = |at: usize| (u32::from(text[at]) * 2 + u32::from(back[at])) / 3;
    Some(format!("#{:02x}{:02x}{:02x}", mix(0), mix(1), mix(2)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAM: &str = "[Roblox Account Manager]\r\nAccountsBG=#1E1F28\r\nAccountsFG=#FFFFFF\r\n\
        ButtonsBG=#292929\r\nButtonsFG=#FFFFFF\r\nButtonsBC=#282828\r\nButtonStyle=Popup\r\n\
        FormsBG=#292929\r\nFormsFG=#FFFFFF\r\nTextBoxesBG=#3A3A3A\r\nTextBoxesBC=#282828";

    #[test]
    fn a_shared_theme_comes_back_the_same() {
        let mine = Theme {
            id: "7".into(),
            name: "Night".into(),
            accent: "#ff8800".into(),
            ..Theme::default()
        };
        let text = mine.write().unwrap();
        assert!(!text.contains("\"id\""));
        let pasted = Theme::read(&format!("look at this ```{text}```")).unwrap();
        assert_eq!(
            pasted,
            Theme {
                id: String::new(),
                ..mine
            }
        );
    }

    #[test]
    fn ram_themes_can_be_pasted() {
        let theme = Theme::read(RAM).unwrap();
        assert_eq!([&theme.window, &theme.list], ["#292929", "#1e1f28"]);
        assert_eq!([&theme.fields, &theme.dim], ["#3a3a3a", "#b7b7b7"]);
        assert!(theme.classic && theme.radius == 0);
        let old = Theme::read("FormsBG=Red\nButtonStyle=Flat").unwrap();
        assert_eq!([&old.window, &old.text], ["#f0f0f0", "#000000"]);
        assert!(!old.classic);
    }

    #[test]
    fn a_theme_can_only_be_colors_and_shapes() {
        for text in ["", "hello", "{}", "}{", "{\"name\":\"x\"}", "[1]"] {
            assert!(matches!(Theme::read(text), Err(Error::NoTheme)), "{text}");
        }
        for wrong in [
            "red",
            "#12",
            "#12345g",
            "url(https://x)",
            "#1234567",
            "#é1234",
        ] {
            let text = format!("{{\"window\":\"{wrong}\",\"text\":\"#ffffff\"}}");
            assert!(
                matches!(Theme::read(&text), Err(Error::BadTheme)),
                "{wrong}"
            );
        }
    }

    #[test]
    fn saved_looks_are_tidied() {
        let long = Theme {
            name: format!("  {}", "é".repeat(90)),
            radius: 200,
            ..Theme::default()
        };
        let looks = Looks {
            ground: "#f0f0f0".into(),
            own: vec![long, Theme::default()],
            title: format!(" My\nalts{}", "é".repeat(90)),
            size: 700,
            ..Looks::default()
        };
        let tidy = looks.checked().unwrap();
        assert_eq!(tidy.own[0].name.chars().count(), LONGEST_NAME);
        assert_eq!((tidy.own[0].radius, &*tidy.own[1].name), (12, "My theme"));
        assert_eq!(tidy.ground(), Some(Color(240, 240, 240, 255)));
        assert!(tidy.title.starts_with("Myaltsé") && tidy.title.chars().count() == LONGEST_NAME);
        assert_eq!(tidy.scale(), 1.0);
        let old: Looks = serde_json::from_str("{\"chosen\":\"ram\"}").unwrap();
        assert_eq!((old.scale(), &*old.title), (1.0, ""));
        let many = vec![Theme::default(); MOST_THEMES + 1];
        let many = Looks { own: many, ..tidy };
        assert!(many.checked().is_err());
    }
}
