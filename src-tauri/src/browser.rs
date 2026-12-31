use std::path::PathBuf;
use std::time::Duration;
use std::{fs, thread};

use tauri::webview::Cookie;
use tauri::{AppHandle, Manager, Runtime, Theme, WebviewUrl, WebviewWindowBuilder};
use tokio::time::sleep;
use url::Url;

use crate::error::Result;
use crate::login::{is_roblox, session_cookie};
use crate::roblox::{COOKIE_NAME, Roblox};
use crate::store::{Account, Store};
use crate::watch::Watch;

// without these Tauri also switches SmartScreen off
pub const ARGUMENTS: &str = "--disable-features=msWebOOUI,msPdfOOUI";
const HOME: &str = "https://www.roblox.com/home";
const CHECK: Duration = Duration::from_secs(5);
const CLEAN_TRIES: usize = 20;
const CLEAN_PAUSE: Duration = Duration::from_millis(500);

pub fn folder<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(app.path().app_local_data_dir()?.join("browsers"))
}

pub fn open<R: Runtime>(app: &AppHandle<R>, account: Account) -> Result<()> {
    let label = label(account.user_id);
    if let Some(open) = app.get_webview_window(&label) {
        let _ = open.unminimize();
        return Ok(open.set_focus()?);
    }
    let blank = Url::parse("about:blank").expect("the blank address is valid");
    let home = Url::parse(HOME).expect("the home address is valid");
    // private windows sharing a folder also share cookies, so each one gets its own
    let data = folder(app)?.join(format!("{}-{}", account.user_id, rand::random::<u32>()));
    let username = account.username.clone();
    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(blank))
        .title(&account.username)
        .inner_size(1100.0, 760.0)
        .theme(Some(Theme::Dark))
        .incognito(true)
        .data_directory(data.clone())
        .additional_browser_args(ARGUMENTS)
        .on_page_load(move |window, page| {
            let _ = window.set_title(&title(&username, page.url()));
        })
        .build()?;
    window.set_cookie(login_cookie(&account.cookie))?;
    window.navigate(home.clone())?;

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut last = account.cookie;
        loop {
            sleep(CHECK).await;
            if app.get_webview_window(&label).is_none() {
                return clean_up(data);
            }
            let watch = app.state::<Watch>();
            let _using = watch.use_cookie().await;
            let Some(cookie) = session_cookie(&window, &home).await else {
                continue;
            };
            if cookie == last {
                continue;
            }
            let owner = app.state::<Roblox>().user(&cookie).await;
            if owner.is_ok_and(|user| user.id == account.user_id) {
                let saved = cookie.clone();
                let _ = app
                    .state::<Store>()
                    .edit_in_memory(account.user_id, |account| account.cookie = saved);
            }
            last = cookie;
        }
    });
    Ok(())
}

pub fn clean_up(data: PathBuf) {
    thread::spawn(move || {
        // Edge holds on to the folder for a moment after its window is gone
        for _ in 0..CLEAN_TRIES {
            thread::sleep(CLEAN_PAUSE);
            if fs::remove_dir_all(&data).is_ok() || !data.exists() {
                break;
            }
        }
        if let Some(all) = data.parent() {
            let _ = fs::remove_dir(all);
        }
    });
}

pub fn close<R: Runtime>(app: &AppHandle<R>, user_ids: &[u64]) {
    for user_id in user_ids {
        if let Some(window) = app.get_webview_window(&label(*user_id)) {
            let _ = window.destroy();
        }
    }
}

// there's no address bar, so a page that only looks like Roblox has to stand out
fn title(username: &str, address: &Url) -> String {
    match address.host_str().filter(|_| !is_roblox(address)) {
        Some(host) => format!("{host}, not Roblox ({username})"),
        None => username.to_owned(),
    }
}

fn label(user_id: u64) -> String {
    format!("browser-{user_id}")
}

fn login_cookie(value: &str) -> Cookie<'static> {
    Cookie::build((COOKIE_NAME, value.to_owned()))
        // the cookie crate drops one leading dot, and without a dot www.roblox.com never gets it
        .domain("..roblox.com")
        .path("/")
        .secure(true)
        .http_only(true)
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_sites_show_in_the_title() {
        let title = |address: &str| title("Name", &Url::parse(address).unwrap());
        assert_eq!(title("about:blank"), "Name");
        assert_eq!(title("https://www.roblox.com/home"), "Name");
        assert_eq!(
            title("https://roblox.com.evil.example/login"),
            "roblox.com.evil.example, not Roblox (Name)"
        );
    }

    #[test]
    fn the_login_covers_every_roblox_site() {
        assert_eq!(login_cookie("value").domain(), Some(".roblox.com"));
    }
}
