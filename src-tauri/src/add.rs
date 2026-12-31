use serde::Serialize;
use tauri::async_runtime::spawn;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::error::{Error, Result};
use crate::import::{self, Entry};
use crate::journal;
use crate::login::{self, Typed};
use crate::prefs::Prefs;
use crate::roblox::{Roblox, User};
use crate::store::{Account, Store};
use crate::watch::Watch;

const CHECKS_AT_ONCE: usize = 4;

#[derive(Default)]
pub struct Report {
    pub added: Vec<Account>,
    pub failed: Vec<Failure>,
}

#[derive(Serialize)]
pub struct Failure {
    line: usize,
    reason: String,
}

impl Report {
    fn note(&mut self, line: usize, outcome: Result<Account>) {
        match outcome {
            Ok(account) => self.added.push(account),
            Err(error) => self.failed.push(Failure {
                line,
                reason: error.to_string(),
            }),
        }
    }
}

fn save<R: Runtime>(
    app: &AppHandle<R>,
    user: User,
    cookie: String,
    password: Option<String>,
) -> Result<Account> {
    let keep = app.state::<Prefs>().settings().save_passwords;
    let password = password.filter(|_| keep);
    let account = app.state::<Store>().log_in(user, cookie, password)?;
    app.state::<Watch>().logged_in(account.user_id);
    journal::note(format!("{} logged in", journal::who(account.user_id)));
    Ok(account)
}

pub async fn log_in<R: Runtime>(app: &AppHandle<R>, typed: Option<Typed>) -> Result<Account> {
    app.state::<Store>().can_add()?;
    let roblox = app.state::<Roblox>();
    let keep = app.state::<Prefs>().settings().save_passwords;
    let (user, cookie, password) = login::run(app, &roblox, typed, keep)
        .await
        .inspect_err(|error| journal::note(format!("Login ended: {error}")))?;
    save(app, user, cookie, password)
}

pub async fn import<R: Runtime>(app: &AppHandle<R>, text: &str) -> Result<Report> {
    app.state::<Store>().can_add()?;
    let mut report = Report::default();
    let (mut cookies, mut logins) = (Vec::new(), Vec::new());
    for (line, entry) in import::parse(text) {
        match entry {
            Entry::Cookie { cookie, password } => cookies.push((line, cookie, password)),
            Entry::Login { username, password } => {
                logins.push((line, Typed { username, password }))
            }
            Entry::Unknown => report.note(line, Err(Error::BadLine)),
        }
    }

    let total = cookies.len() + logins.len();
    let mut done = 0;
    let mut step = || {
        let _ = app.emit_to("main", "import", (done, total));
        done += 1;
    };
    step();

    for batch in cookies.chunks(CHECKS_AT_ONCE) {
        let checks: Vec<_> = batch
            .iter()
            .cloned()
            .map(|(line, cookie, password)| {
                let app = app.clone();
                spawn(async move {
                    let user = app.state::<Roblox>().user(&cookie).await;
                    (line, cookie, password, user)
                })
            })
            .collect();
        for check in checks {
            let (line, cookie, password, user) = check.await?;
            let saved = match user {
                Ok(user) => save(app, user, cookie, password),
                Err(Error::SignedOut) => Err(Error::BadCookie),
                Err(error) => Err(error),
            };
            report.note(line, saved);
            step();
        }
        let _ = app.emit_to("main", "accounts", ());
    }

    let mut logins = logins.into_iter();
    for (line, typed) in logins.by_ref() {
        let outcome = log_in(app, Some(typed)).await;
        let stop = matches!(outcome, Err(Error::LoginCancelled | Error::LoginOpen));
        report.note(line, outcome);
        if stop {
            break;
        }
        step();
        let _ = app.emit_to("main", "accounts", ());
    }
    for (line, _) in logins {
        report.note(line, Err(Error::LoginCancelled));
    }
    report.failed.sort_by_key(|failure| failure.line);
    Ok(report)
}
