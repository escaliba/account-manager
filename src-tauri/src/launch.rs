use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;
use url::form_urlencoded::byte_serialize;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::error::{Error, Result};
use crate::target::Target;

const OWN_FIELDS: [&str; 5] = [
    "launchmode",
    "gameinfo",
    "launchtime",
    "placelauncherurl",
    "browsertrackerid",
];
const OWN_PARAMETERS: [&str; 7] = [
    "request",
    "browserTrackerId",
    "placeId",
    "gameId",
    "userId",
    "accessCode",
    "linkCode",
];

#[derive(Debug, Default, PartialEq)]
pub struct Extra {
    fields: Vec<(String, String)>,
    parameters: Vec<(String, String)>,
}

impl Extra {
    pub fn read(text: &str) -> Result<Self> {
        let mut extra = Self::default();
        for part in text.split_whitespace() {
            let bad = || Error::BadArgument(part.to_owned());
            let at = part.find([':', '=']).ok_or_else(bad)?;
            let (name, value) = (&part[..at], &part[at + 1..]);
            let in_name = |it: u8| it.is_ascii_alphanumeric() || matches!(it, b'_' | b'-');
            if name.is_empty() || !name.bytes().all(in_name) {
                return Err(bad());
            }
            let is_field = part[at..].starts_with(':');
            let own = match is_field {
                true => &OWN_FIELDS[..],
                false => &OWN_PARAMETERS[..],
            };
            if own.iter().any(|it| it.eq_ignore_ascii_case(name)) {
                return Err(Error::TakenArgument(name.to_owned()));
            }
            if is_field {
                // a plus starts the next field, and a quote would end the whole link
                let in_value = |it: u8| it.is_ascii_graphic() && !matches!(it, b'+' | b'"');
                if !value.bytes().all(in_value) {
                    return Err(bad());
                }
                extra.fields.push((name.to_owned(), value.to_owned()));
            } else {
                let decoded = url::form_urlencoded::parse(part.as_bytes()).into_owned();
                extra.parameters.extend(decoded);
            }
        }
        Ok(extra)
    }
}

fn request(target: &Target) -> (&'static str, Vec<(&'static str, String)>) {
    match target {
        Target::Place {
            place_id,
            job_id: None,
        } => (
            "RequestGame",
            vec![
                ("placeId", place_id.to_string()),
                ("isPlayTogetherGame", "false".into()),
            ],
        ),
        Target::Place {
            place_id,
            job_id: Some(job_id),
        } => (
            "RequestGameJob",
            vec![
                ("placeId", place_id.to_string()),
                ("gameId", job_id.clone()),
                ("isPlayTogetherGame", "false".into()),
            ],
        ),
        Target::Private {
            place_id,
            access_code,
            link_code,
        } => {
            let mut fields = vec![("placeId", place_id.to_string())];
            fields.extend(access_code.clone().map(|code| ("accessCode", code)));
            fields.extend(link_code.clone().map(|code| ("linkCode", code)));
            ("RequestPrivateGame", fields)
        }
        Target::User(user_id) => ("RequestFollowUser", vec![("userId", user_id.to_string())]),
    }
}

fn uri(ticket: &str, target: &Target, tracker_id: u64, launched_at: u128, extra: &Extra) -> String {
    let (name, fields) = request(target);
    let mut launcher = Url::parse("https://assetgame.roblox.com/game/PlaceLauncher.ashx")
        .expect("the launcher address is valid");
    launcher
        .query_pairs_mut()
        .append_pair("request", name)
        .append_pair("browserTrackerId", &tracker_id.to_string())
        .extend_pairs(fields)
        .extend_pairs(&extra.parameters);
    let launcher: String = byte_serialize(launcher.as_str().as_bytes()).collect();
    let mut fields = vec![
        ("robloxLocale", "en_us"),
        ("gameLocale", "en_us"),
        ("channel", ""),
        ("LaunchExp", "InApp"),
    ];
    for (name, value) in &extra.fields {
        match fields
            .iter_mut()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
        {
            Some(field) => field.1 = value,
            None => fields.push((name, value)),
        }
    }
    let fields: Vec<String> = fields
        .into_iter()
        .map(|(name, value)| format!("{name}:{value}"))
        .collect();
    format!(
        "roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{launched_at}\
         +placelauncherurl:{launcher}+browsertrackerid:{tracker_id}+{}",
        fields.join("+")
    )
}

pub fn start(ticket: &str, target: &Target, tracker_id: u64, extra: &Extra) -> Result<()> {
    let launched_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let address = uri(ticket, target, tracker_id, launched_at, extra);
    open(&HSTRING::from(address)).map_err(Error::Launch)
}

pub fn open(address: &HSTRING) -> windows::core::Result<()> {
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(address.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn installed() -> bool {
    let mut key = HKEY::default();
    unsafe {
        let opened = RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            w!("roblox-player\\shell\\open\\command"),
            None,
            KEY_READ,
            &mut key,
        )
        .is_ok();
        if opened {
            let _ = RegCloseKey(key);
        }
        opened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launcher(target: &Target) -> String {
        launcher_with(target, &Extra::default())
    }

    fn launcher_with(target: &Target, extra: &Extra) -> String {
        let link = uri("TICKET", target, 42, 1000, extra);
        let encoded = link
            .split("+placelauncherurl:")
            .nth(1)
            .unwrap()
            .split('+')
            .next()
            .unwrap();
        let plain = url::form_urlencoded::parse(format!("x={encoded}").as_bytes())
            .next()
            .unwrap()
            .1
            .into_owned();
        plain.split_once('?').unwrap().1.to_owned()
    }

    #[test]
    fn builds_the_link_roblox_expects() {
        let place = Target::Place {
            place_id: 1818,
            job_id: None,
        };
        assert_eq!(
            uri("TICKET", &place, 42, 1000, &Extra::default()),
            "roblox-player:1+launchmode:play+gameinfo:TICKET+launchtime:1000\
             +placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx\
             %3Frequest%3DRequestGame%26browserTrackerId%3D42%26placeId%3D1818\
             %26isPlayTogetherGame%3Dfalse+browsertrackerid:42\
             +robloxLocale:en_us+gameLocale:en_us+channel:+LaunchExp:InApp"
        );
    }

    #[test]
    fn passes_extra_arguments_on() {
        let place = Target::Place {
            place_id: 1818,
            job_id: None,
        };
        let extra = Extra::read(" channel:zflag  launchexp:Other new:1 launchData=a%20b&c ");
        let extra = extra.unwrap();
        let link = uri("TICKET", &place, 42, 1000, &extra);
        assert!(link.ends_with(
            "+browsertrackerid:42+robloxLocale:en_us+gameLocale:en_us+channel:zflag\
             +LaunchExp:Other+new:1"
        ));
        assert!(launcher_with(&place, &extra).ends_with("&launchData=a+b&c="));
        assert_eq!(Extra::read("").unwrap(), Extra::default());
    }

    #[test]
    fn refuses_arguments_that_would_break_the_link() {
        for bad in [
            "word",
            ":x",
            "a:b+gameinfo:c",
            "a:\"b",
            "na me:x",
            "é:x",
            "a:é",
        ] {
            assert!(
                matches!(Extra::read(bad), Err(Error::BadArgument(_))),
                "{bad}"
            );
        }
        for own in ["gameinfo:x", "BrowserTrackerId:1", "placeid=5", "request=x"] {
            let refused = Extra::read(own);
            assert!(matches!(refused, Err(Error::TakenArgument(_))), "{own}");
        }
    }

    #[test]
    fn asks_for_servers_and_users_the_way_the_website_does() {
        assert_eq!(
            launcher(&Target::Place {
                place_id: 1818,
                job_id: Some("job".into())
            }),
            "request=RequestGameJob&browserTrackerId=42&placeId=1818&gameId=job&isPlayTogetherGame=false"
        );
        assert_eq!(
            launcher(&Target::Private {
                place_id: 1818,
                access_code: None,
                link_code: Some("99".into())
            }),
            "request=RequestPrivateGame&browserTrackerId=42&placeId=1818&linkCode=99"
        );
        assert_eq!(
            launcher(&Target::User(156)),
            "request=RequestFollowUser&browserTrackerId=42&userId=156"
        );
    }
}
