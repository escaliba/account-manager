use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::error::{Error, Result};
use crate::instance::Locks;
use crate::prefs::{Game, Prefs};
use crate::queue::Queue;
use crate::roblox::Roblox;
use crate::store::{Account, Store};
use crate::target::{self, Destination, Target};
use crate::{fps, instance, launch};

const ASYNC_GAP: Duration = Duration::from_secs(1);

pub async fn join<R: Runtime>(
    app: &AppHandle<R>,
    user_ids: &[u64],
    place: &str,
    job: &str,
) -> Result<()> {
    let first = app
        .state::<Store>()
        .get(*user_ids.first().ok_or(Error::UnknownAccount)?)?;
    let target = match target::parse(place, job)? {
        Destination::Ready(target) => target,
        Destination::Shared { code, kind } => {
            let mut cookie = first.cookie.clone();
            let roblox = app.state::<Roblox>();
            let target = roblox.open_share(&mut cookie, &code, kind).await;
            keep_cookie(app, &first, cookie)?;
            target?
        }
    };
    let link = if job.contains("roblox.com/") {
        job
    } else {
        place
    };
    enqueue(app, user_ids, &target)?;
    let _ = app.state::<Prefs>().remember(link);
    Ok(())
}

pub async fn follow<R: Runtime>(
    app: &AppHandle<R>,
    user_ids: &[u64],
    username: &str,
) -> Result<()> {
    let username = username.trim().trim_start_matches('@');
    let first = app
        .state::<Store>()
        .get(*user_ids.first().ok_or(Error::UnknownAccount)?)?;
    let roblox = app.state::<Roblox>();
    let user_id = roblox.user_id(username).await?;
    let mut cookie = first.cookie.clone();
    let in_game = roblox.in_game(&mut cookie, user_id).await;
    keep_cookie(app, &first, cookie)?;
    if matches!(in_game, Ok(false)) {
        return Err(Error::NotInGame(username.to_owned()));
    }
    enqueue(app, user_ids, &Target::User(user_id))
}

pub fn enqueue<R: Runtime>(app: &AppHandle<R>, user_ids: &[u64], target: &Target) -> Result<()> {
    if !launch::installed() {
        return Err(Error::RobloxMissing);
    }
    app.state::<Queue>().add(user_ids, target);
    Ok(())
}

pub fn queue<R: Runtime>(app: &AppHandle<R>) -> (Queue, impl Future<Output = ()> + Send + use<R>) {
    let (gap, launcher, reporter) = (app.clone(), app.clone(), app.clone());
    Queue::new(
        move || {
            let settings = gap.state::<Prefs>().settings();
            if settings.async_launch {
                ASYNC_GAP
            } else {
                Duration::from_secs(settings.delay.into())
            }
        },
        move |user_id, target| Box::pin(launch(launcher.clone(), user_id, target)),
        move |progress| {
            let _ = reporter.emit_to("main", "launch", progress);
        },
    )
}

async fn launch<R: Runtime>(
    app: AppHandle<R>,
    user_id: u64,
    target: Target,
) -> Result<Option<String>> {
    let account = app.state::<Store>().get(user_id)?;
    let settings = app.state::<Prefs>().settings();
    app.state::<Locks>().set(settings.multi);
    let mut cookie = account.cookie.clone();
    let ticket = app.state::<Roblox>().ticket(&mut cookie).await;
    keep_cookie(&app, &account, cookie)?;
    let ticket = ticket?;

    let folder = roblox_folder(&app)?;
    let limit = settings.limit_fps.then_some(settings.fps);
    let started = tauri::async_runtime::spawn_blocking(move || {
        if settings.close_old {
            instance::close(account.tracker_id);
        }
        let fps = limit.map(|cap| fps::apply(&folder, cap));
        launch::start(&ticket, &target, account.tracker_id).map(|()| fps)
    });
    let fps = started.await??;
    app.state::<Store>()
        .edit(user_id, |account| account.last_used = now())?;
    Ok(match fps {
        Some(Err(error)) => Some(format!("FPS not set: {error}")),
        _ => None,
    })
}

fn roblox_folder<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    Ok(app.path().local_data_dir()?.join("Roblox"))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

fn keep_cookie<R: Runtime>(app: &AppHandle<R>, account: &Account, cookie: String) -> Result<()> {
    if cookie == account.cookie {
        return Ok(());
    }
    app.state::<Store>()
        .edit(account.user_id, |saved| saved.cookie = cookie)
}

pub async fn fill_games<R: Runtime>(app: &AppHandle<R>) -> Result<()> {
    let (prefs, roblox) = (app.state::<Prefs>(), app.state::<Roblox>());
    let mut games = prefs.get()?.unique();
    for game in &mut games {
        if game.place_id.is_none() {
            game.place_id = shared_place(app, game).await;
        }
        if let (None, Some(place_id)) = (game.universe_id, game.place_id) {
            game.universe_id = roblox.universe_of(place_id).await.unwrap_or_default();
        }
    }
    let universe_ids: Vec<u64> = games.iter().filter_map(|game| game.universe_id).collect();
    let universes = roblox.universes(&universe_ids).await?;
    for game in &mut games {
        if let Some(universe) = game.universe_id.and_then(|id| universes.get(&id)) {
            game.name = Some(universe.name.clone());
        }
    }
    prefs.fill(&games)
}

async fn shared_place<R: Runtime>(app: &AppHandle<R>, game: &Game) -> Option<u64> {
    let Ok(Destination::Shared { code, kind }) = target::parse_place(&game.text) else {
        return None;
    };
    for account in app.state::<Store>().all().ok()? {
        let mut cookie = account.cookie.clone();
        let roblox = app.state::<Roblox>();
        let target = roblox.open_share(&mut cookie, &code, kind).await;
        keep_cookie(app, &account, cookie).ok()?;
        match target {
            Ok(Target::Place { place_id, .. } | Target::Private { place_id, .. }) => {
                return Some(place_id);
            }
            Err(Error::SignedOut) => {}
            _ => return None,
        }
    }
    None
}
