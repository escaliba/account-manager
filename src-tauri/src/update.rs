use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::time::sleep;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};

use crate::error::{Error, Result};
use crate::prefs::Prefs;
use crate::store::Store;
use crate::{clipboard, instance, journal};

const FIRST_CHECK: Duration = Duration::from_secs(5);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const TRY_AGAIN: Duration = Duration::from_secs(30 * 60);
const FOLDER: &str = "update";
const RELEASE: &str = "release.json";
const SETUP: &str = "setup.bin";
const ANSWER_TIME: Duration = Duration::from_secs(30);
const DOWNLOAD_TIME: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    #[default]
    Idle,
    Checking,
    Current,
    Downloading,
    Ready,
    Failed,
}

#[derive(Clone, Default, Serialize)]
pub struct View {
    installed: bool,
    current: String,
    state: State,
    version: Option<String>,
    notes: Option<String>,
    percent: u64,
    problem: Option<String>,
    checked_at: Option<u64>,
}

struct Ready {
    update: Update,
    setup: Vec<u8>,
}

#[derive(Default)]
pub struct Updates {
    view: Mutex<View>,
    ready: Mutex<Option<Ready>>,
    checking: tokio::sync::Mutex<()>,
    news: Mutex<Option<String>>,
}

impl Updates {
    pub fn new<R: Runtime>(app: &AppHandle<R>) -> Self {
        let updates = Self::default();
        *held(&updates.view) = View {
            installed: is_installed(),
            current: app.package_info().version.to_string(),
            ..View::default()
        };
        let version = app.package_info().version.to_string();
        let is_new = app.state::<Prefs>().is_updated_to(&version);
        *held(&updates.news) = is_new.then_some(version);
        updates
    }

    pub fn take_news(&self) -> Option<String> {
        held(&self.news).take()
    }

    pub fn view(&self) -> View {
        held(&self.view).clone()
    }

    pub fn ready(&self) -> Option<String> {
        let ready = held(&self.ready);
        ready.as_ref().map(|it| it.update.version.clone())
    }
}

fn held<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

// a copy that was only built has no uninstaller, and an update would land next to it
fn is_installed() -> bool {
    let path = std::env::current_exe().ok();
    path.is_some_and(|it| it.with_file_name("uninstall.exe").exists())
}

pub async fn run<R: Runtime>(app: AppHandle<R>) {
    if !app.state::<Updates>().view().installed {
        return;
    }
    sleep(FIRST_CHECK).await;
    loop {
        if app.state::<Prefs>().settings().auto_update {
            check(&app).await;
        }
        let failed = app.state::<Updates>().view().state == State::Failed;
        sleep(if failed { TRY_AGAIN } else { CHECK_EVERY }).await;
    }
}

pub async fn check<R: Runtime>(app: &AppHandle<R>) {
    let updates = app.state::<Updates>();
    let _only_one = updates.checking.lock().await;
    if updates.ready().is_some() {
        return;
    }
    {
        let mut view = held(&updates.view);
        view.state = State::Checking;
        view.problem = None;
    }
    let outcome = fetch(app).await;
    let mut view = held(&updates.view);
    view.checked_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|since| since.as_millis() as u64);
    view.state = match outcome {
        Ok(true) => State::Ready,
        Ok(false) => State::Current,
        Err(error) => {
            journal::note(format!("Update check failed: {error}"));
            view.problem = Some(explain(&error));
            State::Failed
        }
    };
}

async fn fetch<R: Runtime>(app: &AppHandle<R>) -> tauri_plugin_updater::Result<bool> {
    let updater = app
        .updater_builder()
        .timeout(ANSWER_TIME)
        .on_before_exit(clipboard::clear_secret)
        .build()?;
    let Some(mut update) = updater.check().await? else {
        journal::detail(|| "No newer version".into());
        return Ok(false);
    };
    journal::note(format!("Downloading version {}", update.version));
    let updates = app.state::<Updates>();
    {
        let mut view = held(&updates.view);
        view.state = State::Downloading;
        view.percent = 0;
        view.version = Some(update.version.clone());
        view.notes.clone_from(&update.body);
    }
    update.timeout = Some(DOWNLOAD_TIME);
    let mut loaded = 0;
    let progress = |size: usize, whole: Option<u64>| {
        loaded += size as u64;
        if let Some(whole) = whole.filter(|it| *it > 0) {
            held(&updates.view).percent = (100 * loaded / whole).min(100);
        }
    };
    let setup = update.download(progress, || ()).await?;
    journal::note(format!("Version {} is ready", update.version));
    if app.state::<Prefs>().settings().auto_update
        && let Err(error) = keep(app, &update, &setup)
    {
        journal::note(format!("The update couldn't be kept for later: {error}"));
    }
    *held(&updates.ready) = Some(Ready { update, setup });
    Ok(true)
}

fn folder<R: Runtime>(app: &AppHandle<R>) -> Option<PathBuf> {
    Some(app.path().app_local_data_dir().ok()?.join(FOLDER))
}

fn keep<R: Runtime>(app: &AppHandle<R>, update: &Update, setup: &[u8]) -> std::io::Result<()> {
    let Some(folder) = folder(app) else {
        return Ok(());
    };
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder)?;
    fs::write(folder.join(SETUP), setup)?;
    fs::write(folder.join(RELEASE), update.raw_json.to_string())
}

fn kept<R: Runtime>(app: &AppHandle<R>) -> Option<Ready> {
    let folder = folder(app)?;
    let release = fs::read(folder.join(RELEASE)).ok();
    let setup = fs::read(folder.join(SETUP)).ok();
    // only one try, or a setup that fails would keep the app from ever opening
    let _ = fs::remove_dir_all(&folder);
    let release = serde_json::from_slice(&release?).ok()?;
    let updater = app
        .updater_builder()
        .on_before_exit(clipboard::clear_secret)
        .build()
        .ok()?;
    let (update, setup) = (updater.restore_update(release).ok()??, setup?);
    update.verify(&setup).ok()?;
    Some(Ready { update, setup })
}

// for people who shut the PC down without closing the app, which skips the install on exit
pub fn install_kept<R: Runtime>(app: &AppHandle<R>) {
    let updates = app.state::<Updates>();
    let wanted = app.state::<Prefs>().settings().auto_update && updates.view().installed;
    if !wanted || !instance::clients().is_empty() {
        return;
    }
    *held(&updates.ready) = kept(app);
    if install(app, true).is_err() {
        held(&updates.ready).take();
    }
}

fn explain(error: &tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error as Problem;
    match error {
        Problem::ReleaseNotFound => "There's no public release yet".into(),
        Problem::Reqwest(_) | Problem::Network(_) => "Can't reach GitHub".into(),
        Problem::Minisign(_)
        | Problem::Base64(_)
        | Problem::SignatureUtf8(_)
        | Problem::MissingSignedVersion
        | Problem::SignedVersionMismatch { .. } => {
            "That update isn't signed right, so it was thrown away".into()
        }
        other => other.to_string(),
    }
}

pub fn install<R: Runtime>(app: &AppHandle<R>, reopen: bool) -> Result<()> {
    let updates = app.state::<Updates>();
    if updates.ready().is_none() {
        return Ok(());
    }
    let current = app.package_info().version.to_string();
    app.state::<Store>().keep_before_update(&current)?;
    app.state::<Prefs>().keep_before_update(&current)?;
    if let Some(folder) = folder(app) {
        let _ = fs::remove_dir_all(folder);
    }
    let Some(Ready { update, setup }) = held(&updates.ready).take() else {
        return Ok(());
    };
    journal::note(format!("Installing version {}", update.version));
    let update = update.restart_after_install(reopen);
    // this ends the app, so anything after it means the setup didn't start
    let outcome = update.install(&setup);
    *held(&updates.ready) = Some(Ready { update, setup });
    outcome.map_err(|error| Error::Update(explain(&error)))
}

pub fn install_on_exit<R: Runtime>(app: &AppHandle<R>) {
    let windows_is_closing = unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0;
    if app.state::<Prefs>().settings().auto_update && !windows_is_closing {
        let _ = install(app, false);
    }
}
