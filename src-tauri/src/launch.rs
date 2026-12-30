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

fn uri(ticket: &str, target: &Target, tracker_id: u64, launched_at: u128) -> String {
    let (name, fields) = request(target);
    let mut launcher = Url::parse("https://assetgame.roblox.com/game/PlaceLauncher.ashx")
        .expect("the launcher address is valid");
    launcher
        .query_pairs_mut()
        .append_pair("request", name)
        .append_pair("browserTrackerId", &tracker_id.to_string())
        .extend_pairs(fields);
    let launcher: String = byte_serialize(launcher.as_str().as_bytes()).collect();
    format!(
        "roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{launched_at}\
         +placelauncherurl:{launcher}+browsertrackerid:{tracker_id}\
         +robloxLocale:en_us+gameLocale:en_us+channel:+LaunchExp:InApp"
    )
}

pub fn start(ticket: &str, target: &Target, tracker_id: u64) -> Result<()> {
    let launched_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let address = HSTRING::from(uri(ticket, target, tracker_id, launched_at));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(address.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(Error::Launch)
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
        let link = uri("TICKET", target, 42, 1000);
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
            uri("TICKET", &place, 42, 1000),
            "roblox-player:1+launchmode:play+gameinfo:TICKET+launchtime:1000\
             +placelauncherurl:https%3A%2F%2Fassetgame.roblox.com%2Fgame%2FPlaceLauncher.ashx\
             %3Frequest%3DRequestGame%26browserTrackerId%3D42%26placeId%3D1818\
             %26isPlayTogetherGame%3Dfalse+browsertrackerid:42\
             +robloxLocale:en_us+gameLocale:en_us+channel:+LaunchExp:InApp"
        );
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
