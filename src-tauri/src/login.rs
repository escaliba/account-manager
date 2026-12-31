use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};
use url::Url;

use crate::browser;
use crate::error::{Error, Result};
use crate::roblox::{COOKIE_NAME, Roblox, User};

pub const WINDOW: &str = "login";
const LOGIN_URL: &str = "https://www.roblox.com/login";
const POLL: Duration = Duration::from_millis(250);
const POLLS_PER_COOKIE_CHECK: u32 = 3;
const POLLS_BEFORE_LOG_IN: u32 = 6;

const READ_FIELDS: &str = r#"(() => {
  const text = (id) => document.getElementById(id)?.value ?? "";
  return [text("login-username"), text("login-password")];
})()"#;

const FILL_FIELDS: &str = r#"((username, password) => {
  const name = document.getElementById("login-username");
  const secret = document.getElementById("login-password");
  if (!name || !secret) return false;
  if (name.value === username && secret.value === password) return true;
  const { set } = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
  for (const [field, text] of [[name, username], [secret, password]]) {
    set.call(field, text);
    for (const type of ["input", "change"]) field.dispatchEvent(new Event(type, { bubbles: true }));
  }
  return false;
})"#;

const PRESS_LOG_IN: &str = r#"(() => {
  const form = document.getElementById("login-password")?.form;
  const button = form?.querySelector("[type=submit]") ?? document.getElementById("login-button");
  if (!button || button.disabled) return false;
  button.click();
  return true;
})()"#;
pub struct Typed {
    pub username: String,
    pub password: String,
}

impl Typed {
    fn belongs_to(&self, user: &User) -> bool {
        let name = self.username.trim();
        let digits = name.trim_start_matches('+');
        let is_phone = !digits.is_empty() && digits.bytes().all(|it| it.is_ascii_digit());
        name.eq_ignore_ascii_case(&user.name) || name.contains('@') || is_phone
    }
}

pub async fn run<R: Runtime>(
    app: &AppHandle<R>,
    roblox: &Roblox,
    typed: Option<Typed>,
    wants_password: bool,
) -> Result<(User, String, Option<String>)> {
    if let Some(open) = app.get_webview_window(WINDOW) {
        let _ = open.set_focus();
        return Err(Error::LoginOpen);
    }
    let address = Url::parse(LOGIN_URL).expect("the login address is valid");
    // a shared folder would start the next login already signed in as the last account
    let data = browser::folder(app)?.join(format!("login-{}", rand::random::<u32>()));
    let window = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(address.clone()))
        .title("Log in to Roblox")
        .inner_size(480.0, 780.0)
        .theme(Some(tauri::Theme::Dark))
        .incognito(true)
        .data_directory(data.clone())
        .additional_browser_args(browser::ARGUMENTS)
        .on_navigation(is_roblox)
        .build()?;

    let result = wait_for_user(app, &window, &address, roblox, typed, wants_password).await;
    let _ = window.destroy();
    while app.get_webview_window(WINDOW).is_some() {
        sleep(Duration::from_millis(50)).await;
    }
    browser::clean_up(data);
    result
}

async fn wait_for_user<R: Runtime>(
    app: &AppHandle<R>,
    window: &WebviewWindow<R>,
    address: &Url,
    roblox: &Roblox,
    mut to_type: Option<Typed>,
    wants_password: bool,
) -> Result<(User, String, Option<String>)> {
    let mut rejected = String::new();
    let mut seen: Option<Typed> = None;
    let (mut polls, mut held) = (0, 0);
    loop {
        sleep(POLL).await;
        if app.get_webview_window(WINDOW).is_none() {
            return Err(Error::LoginCancelled);
        }
        if let Some(typed) = &to_type {
            // the page swaps its layout while loading, which empties the fields again
            held = match says_yes(window, fill_script(typed)).await {
                true => held + 1,
                false => 0,
            };
            if held >= POLLS_BEFORE_LOG_IN && says_yes(window, PRESS_LOG_IN.into()).await {
                to_type = None;
            }
        }
        if wants_password && let Some(typed) = typed_fields(window).await {
            seen = Some(typed);
        }
        polls += 1;
        if polls % POLLS_PER_COOKIE_CHECK != 0 {
            continue;
        }
        let Some(cookie) = session_cookie(window, address).await else {
            continue;
        };
        if cookie == rejected {
            continue;
        }
        match roblox.user(&cookie).await {
            Ok(user) => {
                let password = seen
                    .filter(|typed| typed.belongs_to(&user))
                    .map(|typed| typed.password);
                return Ok((user, cookie, password));
            }
            Err(Error::SignedOut) => rejected = cookie,
            Err(error) => return Err(error),
        }
    }
}

fn fill_script(typed: &Typed) -> String {
    let text = |value: &str| serde_json::Value::from(value).to_string();
    let (username, password) = (text(&typed.username), text(&typed.password));
    format!("{FILL_FIELDS}({username}, {password})")
}

async fn typed_fields<R: Runtime>(window: &WebviewWindow<R>) -> Option<Typed> {
    let answer = run_script(window, READ_FIELDS.into()).await?;
    let (username, password): (String, String) = serde_json::from_str(&answer).ok()?;
    (!password.is_empty()).then_some(Typed { username, password })
}

async fn says_yes<R: Runtime>(window: &WebviewWindow<R>, script: String) -> bool {
    run_script(window, script).await.as_deref() == Some("true")
}

async fn run_script<R: Runtime>(window: &WebviewWindow<R>, script: String) -> Option<String> {
    let (reply, answer) = oneshot::channel();
    let reply = Mutex::new(Some(reply));
    window
        .eval_with_callback(script, move |text| {
            if let Some(reply) = reply.lock().ok().and_then(|mut reply| reply.take()) {
                let _ = reply.send(text);
            }
        })
        .ok()?;
    timeout(Duration::from_secs(2), answer).await.ok()?.ok()
}

pub async fn session_cookie<R: Runtime>(
    window: &WebviewWindow<R>,
    address: &Url,
) -> Option<String> {
    let window = window.clone();
    let address = address.clone();
    // reading WebView2 cookies blocks on the UI thread, so it can't run on the async one
    let read = tauri::async_runtime::spawn_blocking(move || window.cookies_for_url(address));
    let cookies = timeout(Duration::from_secs(5), read)
        .await
        .ok()?
        .ok()?
        .ok()?;
    cookies
        .iter()
        .find(|cookie| cookie.name() == COOKIE_NAME && !cookie.value().is_empty())
        .map(|cookie| cookie.value().to_owned())
}

pub fn is_roblox(address: &Url) -> bool {
    address.scheme() == "https"
        && address
            .host_str()
            .is_some_and(|host| host == "roblox.com" || host.ends_with(".roblox.com"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_window_only_opens_roblox_over_https() {
        let allowed = |address: &str| is_roblox(&Url::parse(address).unwrap());
        assert!(allowed("https://www.roblox.com/login"));
        assert!(allowed("https://roblox.com/"));
        assert!(!allowed("http://www.roblox.com/login"));
        assert!(!allowed("https://notroblox.com/login"));
        assert!(!allowed("https://roblox.com.evil.example/login"));
    }

    #[test]
    fn a_password_is_only_kept_for_the_account_it_was_typed_for() {
        let user = User {
            id: 1,
            name: "Builderman".into(),
            display_name: String::new(),
        };
        let typed = |username: &str| Typed {
            username: username.into(),
            password: "secret".into(),
        };
        for name in ["builderman", " Builderman ", "me@example.com", "+15550100"] {
            assert!(typed(name).belongs_to(&user), "{name}");
        }
        for name in ["", "+", "someone_else"] {
            assert!(!typed(name).belongs_to(&user), "{name}");
        }
    }

    #[test]
    fn typed_text_cannot_break_out_of_the_script() {
        let script = fill_script(&Typed {
            username: "a\"); alert(1); (\"".into(),
            password: "back\\slash \"quote\"\n".into(),
        });
        assert!(script.ends_with(r#"("a\"); alert(1); (\"", "back\\slash \"quote\"\n")"#));
    }
}
