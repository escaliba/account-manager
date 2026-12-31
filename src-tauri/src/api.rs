use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::json;
use tauri::async_runtime::{JoinHandle, spawn};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::net::TcpListener;
use tokio::time::sleep;

use crate::actions;
use crate::error::{Error, Result};
use crate::journal;
use crate::prefs::{Prefs, Settings};
use crate::store::{Account, Store};
use crate::target::{Target, is_code};

// wrong passwords wait in line, so guessing takes forever
static WRONG_PASSWORD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const WRONG_PASSWORD_WAIT: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct Api {
    server: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    problem: Mutex<Option<String>>,
}

impl Api {
    pub async fn apply<R: Runtime>(&self, app: &AppHandle<R>, settings: &Settings) {
        let mut server = self.server.lock().await;
        if let Some(running) = server.take() {
            running.abort();
            let _ = running.await;
        }
        let started = match settings.api {
            true => start(app.clone(), settings.api_port).await.map(Some),
            false => Ok(None),
        };
        let mut problem = self.problem.lock().unwrap_or_else(PoisonError::into_inner);
        match started {
            Ok(running) => {
                *server = running;
                *problem = None;
            }
            Err(error) => {
                journal::note(format!("API can't use port {}: {error}", settings.api_port));
                *problem = Some(format!("Port {} is taken", settings.api_port));
            }
        }
    }

    pub fn problem(&self) -> Option<String> {
        self.problem
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

async fn start<R: Runtime>(app: AppHandle<R>, port: u16) -> std::io::Result<JoinHandle<()>> {
    let v4 = TcpListener::bind(("127.0.0.1", port)).await?;
    let v6 = TcpListener::bind(("::1", port)).await;
    let router = Router::new().fallback(handle::<R>).with_state(app);
    Ok(spawn(async move {
        let second = async {
            if let Ok(v6) = v6 {
                let _ = axum::serve(v6, router.clone()).await;
            }
        };
        let _ = tokio::join!(axum::serve(v4, router.clone()).into_future(), second);
    }))
}

struct Reply {
    status: StatusCode,
    text: String,
}

fn reply(status: StatusCode, text: impl Into<String>) -> Reply {
    Reply {
        status,
        text: text.into(),
    }
}

fn done(text: impl Into<String>) -> Reply {
    reply(StatusCode::OK, text)
}

fn refused(text: impl Into<String>) -> Reply {
    reply(StatusCode::BAD_REQUEST, text)
}

fn not_allowed() -> Reply {
    reply(StatusCode::UNAUTHORIZED, "Method not allowed")
}

async fn handle<R: Runtime>(
    State(app): State<AppHandle<R>>,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let query: HashMap<String, String> = query
        .into_iter()
        .map(|(name, value)| (name.to_ascii_lowercase(), value))
        .collect();
    let (path, v2) = match uri.path().strip_prefix("/v2/") {
        Some(rest) => (rest, true),
        None => (uri.path().trim_start_matches('/'), false),
    };
    let answer = if from_a_website(&headers) {
        reply(StatusCode::FORBIDDEN, "Websites can't use this")
    } else {
        answer(&app, path, &query, body)
            .await
            .unwrap_or_else(|error| refused(error.to_string()))
    };
    journal::detail(|| format!("API {path}: {}", answer.status.as_u16()));
    let success = answer.status.is_success();
    let text = match v2 {
        true => json!({ "Success": success, "Message": answer.text }).to_string(),
        false => answer.text,
    };
    (answer.status, text).into_response()
}

fn from_a_website(headers: &HeaderMap) -> bool {
    let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let host = text("host").unwrap_or_default();
    let host = host.rsplit_once(':').map_or(host, |(name, _)| name);
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    let from_page = text("sec-fetch-site").is_some_and(|site| site != "none");
    !local || from_page || headers.contains_key("origin")
}

async fn answer<R: Runtime>(
    app: &AppHandle<R>,
    method: &str,
    query: &HashMap<String, String>,
    body: String,
) -> Result<Reply> {
    let settings = app.state::<Prefs>().settings();
    let store = app.state::<Store>();
    let text = |name: &str| query.get(name).map(String::as_str).unwrap_or_default();
    let is_on = |name: &str| text(name).eq_ignore_ascii_case("true");

    if method == "Running" {
        return Ok(done("true"));
    }
    if !settings.api || !same(text("password"), &settings.api_password) {
        let _turn = WRONG_PASSWORD.lock().await;
        sleep(WRONG_PASSWORD_WAIT).await;
        return Ok(reply(StatusCode::UNAUTHORIZED, "Invalid Password"));
    }

    if matches!(method, "GetAccounts" | "GetAccountsJson") {
        if !settings.api_accounts {
            return Ok(not_allowed());
        }
        let group = text("group");
        let accounts: Vec<Account> = store
            .all()?
            .into_iter()
            .filter(|account| group.is_empty() || account.group() == group)
            .collect();
        return Ok(done(match method {
            "GetAccounts" => names(&accounts),
            _ => described(&accounts),
        }));
    }

    let known = [
        "LaunchAccount",
        "FollowUser",
        "GetAlias",
        "GetDescription",
        "SetAlias",
        "SetDescription",
        "AppendDescription",
    ];
    if !known.contains(&method) {
        return Ok(reply(StatusCode::NOT_FOUND, "404 not found"));
    }
    let wanted = text("account");
    if wanted.is_empty() {
        return Ok(refused("Empty Account"));
    }
    let account = store.find(|account| {
        account.username.eq_ignore_ascii_case(wanted) || account.user_id.to_string() == wanted
    });
    let account = match account {
        Err(Error::UnknownAccount) => return Ok(refused("Invalid Account")),
        account => account?,
    };
    let name = &account.username;

    Ok(match method {
        "GetAlias" => done(account.alias),
        "GetDescription" => done(account.description),
        "LaunchAccount" | "FollowUser" if !settings.api_launch => not_allowed(),
        "FollowUser" if text("username").is_empty() => refused("Invalid Username Parameter"),
        "FollowUser" => {
            actions::follow(app, &[account.user_id], text("username")).await?;
            done(format!("Joining {}'s game on {name}", text("username")))
        }
        "LaunchAccount" => {
            let Ok(place_id) = text("placeid").trim().parse::<u64>() else {
                return Ok(refused("Invalid PlaceId"));
            };
            let job = text("jobid");
            let by_code = is_on("joinvip") && !job.contains("roblox.com/");
            if is_on("followuser") {
                actions::enqueue(app, &[account.user_id], &Target::User(place_id))?;
            } else if by_code {
                if !is_code(job) {
                    return Ok(refused("Invalid JobId"));
                }
                let target = Target::Private {
                    place_id,
                    access_code: Some(job.to_owned()),
                    link_code: None,
                };
                actions::enqueue(app, &[account.user_id], &target)?;
            } else {
                let place = place_id.to_string();
                actions::join(app, &[account.user_id], &place, job, false).await?;
            }
            done(format!("Launched {name} to {place_id}"))
        }
        _ if !settings.api_edit => not_allowed(),
        _ if body.is_empty() => refused("Empty Body"),
        _ => {
            store.edit(account.user_id, |account| match method {
                "SetAlias" => account.alias = body.clone(),
                "SetDescription" => account.description = body.clone(),
                _ => account.description.push_str(&body),
            })?;
            let _ = app.emit_to("main", "accounts", ());
            done(match method {
                "SetAlias" => format!("Set Alias of {name} to {body}"),
                "SetDescription" => format!("Set Description of {name} to {body}"),
                _ => format!("Appended Description of {name} with {body}"),
            })
        }
    })
}

fn names(accounts: &[Account]) -> String {
    let names: Vec<&str> = accounts.iter().map(|it| it.username.as_str()).collect();
    names.join(",")
}

fn described(accounts: &[Account]) -> String {
    let accounts: Vec<_> = accounts
        .iter()
        .map(|account| {
            json!({
                "Username": account.username,
                "UserID": account.user_id,
                "Alias": account.alias,
                "Description": account.description,
                "Group": account.group(),
                "LastUsed": account.last_used as f64 / 1000.0,
                "Cookie": null,
                "Fields": {},
            })
        })
        .collect();
    json!(accounts).to_string()
}

fn same(given: &str, expected: &str) -> bool {
    let differences = given
        .bytes()
        .zip(expected.bytes())
        .fold(0, |sum, (a, b)| sum | (a ^ b));
    given.len() == expected.len() && differences == 0 && !expected.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inside::Part;
    use crate::roblox::User;
    use tauri::test::{MockRuntime, mock_app};

    const PASSWORD: &str = "test-password";

    fn app(
        folder: &tempfile::TempDir,
        change: impl FnOnce(&mut Settings),
    ) -> AppHandle<MockRuntime> {
        let app = mock_app().handle().clone();
        let store = Store::open(folder.path().join("accounts.dat"));
        for (id, name) in [(1, "First"), (2, "Second")] {
            let user = User {
                id,
                name: name.into(),
                display_name: name.into(),
            };
            store
                .log_in(user, "secret-cookie".into(), Some("secret-password".into()))
                .unwrap();
        }
        store.move_to(&[2], "alts", None).unwrap();
        let prefs = Prefs::open(folder.path().join("settings.dat"));
        let mut settings = Settings {
            api: true,
            api_password: PASSWORD.into(),
            ..Settings::default()
        };
        change(&mut settings);
        prefs.save_settings(settings).unwrap();
        app.manage(store);
        app.manage(prefs);
        app
    }

    async fn ask(
        app: &AppHandle<MockRuntime>,
        method: &str,
        query: &[(&str, &str)],
        body: &str,
    ) -> (u16, String) {
        let query = query
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let reply = answer(app, method, &query, body.into()).await.unwrap();
        (reply.status.as_u16(), reply.text)
    }

    #[tokio::test]
    async fn answers_like_ram_and_never_hands_out_cookies() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, |settings| settings.api_edit = true);
        let key = ("password", PASSWORD);
        assert_eq!(ask(&app, "Running", &[], "").await, (200, "true".into()));
        assert_eq!(
            ask(&app, "GetAccounts", &[key], "").await,
            (200, "First,Second".into())
        );
        assert_eq!(
            ask(&app, "GetAccounts", &[key, ("group", "alts")], "")
                .await
                .1,
            "Second"
        );
        assert_eq!(
            ask(
                &app,
                "SetDescription",
                &[key, ("account", "first")],
                "druid"
            )
            .await
            .0,
            200
        );
        assert_eq!(
            ask(&app, "AppendDescription", &[key, ("account", "1")], " nobi")
                .await
                .0,
            200
        );
        assert_eq!(
            ask(&app, "GetDescription", &[key, ("account", "First")], "")
                .await
                .1,
            "druid nobi"
        );
        let all = ask(
            &app,
            "GetAccountsJson",
            &[key, ("includecookies", "true")],
            "",
        )
        .await
        .1;
        assert!(all.contains("druid nobi") && !all.contains("secret"));
        assert_eq!(
            ask(&app, "GetCookie", &[key, ("account", "First")], "")
                .await
                .0,
            404
        );
        assert_eq!(
            ask(&app, "LaunchAccount", &[key, ("account", "nobody")], "").await,
            (400, "Invalid Account".into())
        );
        assert_eq!(
            ask(
                &app,
                "LaunchAccount",
                &[key, ("account", "First"), ("placeid", "x")],
                ""
            )
            .await,
            (400, "Invalid PlaceId".into())
        );
    }

    #[tokio::test]
    async fn knows_nothing_about_a_locked_group() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, |settings| settings.api_edit = true);
        let store = app.state::<Store>();
        store.set_password("", Some("long enough"), false).unwrap();
        store.lock_group("alts", true).unwrap();
        let key = ("password", PASSWORD);
        let second = ("account", "Second");
        for running in [true, false] {
            store.lock(Part::Groups).unwrap();
            if !running {
                store.let_go(Part::Groups).unwrap();
            }
            assert_eq!(ask(&app, "GetAccounts", &[key], "").await.1, "First");
            for method in ["LaunchAccount", "GetDescription", "SetAlias"] {
                assert_eq!(
                    ask(&app, method, &[key, second, ("placeid", "1")], "x").await,
                    (400, "Invalid Account".into())
                );
            }
        }
    }

    #[tokio::test]
    async fn needs_the_password_and_each_permission() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, |settings| {
            settings.api_accounts = false;
            settings.api_launch = false;
        });
        for wrong in [
            &[][..],
            &[("password", "")],
            &[("password", "test-passworD")],
        ] {
            assert_eq!(
                ask(&app, "GetAccounts", wrong, "").await,
                (401, "Invalid Password".into())
            );
        }
        let key = ("password", PASSWORD);
        let first = ("account", "First");
        assert_eq!(ask(&app, "GetAccounts", &[key], "").await.0, 401);
        assert_eq!(
            ask(&app, "LaunchAccount", &[key, first, ("placeid", "1")], "")
                .await
                .0,
            401
        );
        assert_eq!(ask(&app, "SetAlias", &[key, first], "x").await.0, 401);
    }

    #[test]
    fn turns_web_pages_away() {
        let headers = |pairs: &[(&'static str, &'static str)]| {
            pairs
                .iter()
                .map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()))
                .collect::<HeaderMap>()
        };
        assert!(!from_a_website(&headers(&[("host", "localhost:7963")])));
        assert!(!from_a_website(&headers(&[("host", "[::1]:7963")])));
        assert!(!from_a_website(&headers(&[
            ("host", "127.0.0.1:7963"),
            ("sec-fetch-site", "none")
        ])));
        assert!(from_a_website(&headers(&[("host", "evil.example:7963")])));
        assert!(from_a_website(&headers(&[
            ("host", "localhost:7963"),
            ("sec-fetch-site", "cross-site")
        ])));
        assert!(from_a_website(&headers(&[
            ("host", "localhost:7963"),
            ("origin", "https://evil.example")
        ])));
    }
}
