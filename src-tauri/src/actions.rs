use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rand::seq::SliceRandom;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::time::sleep;

use crate::error::{Error, Result};
use crate::instance::Locks;
use crate::prefs::{Game, Prefs};
use crate::queue::Queue;
use crate::roblox::{Roblox, Server, ServerQuery};
use crate::signin::SignInFiles;
use crate::store::{Account, Store};
use crate::target::{self, Destination, Target};
use crate::watch::Watch;
use crate::{fps, instance, journal, launch, servers};

const ASYNC_GAP: Duration = Duration::from_secs(1);

pub async fn join<R: Runtime>(
    app: &AppHandle<R>,
    user_ids: &[u64],
    place: &str,
    job: &str,
    shuffle: bool,
) -> Result<()> {
    let first = app
        .state::<Store>()
        .get(*user_ids.first().ok_or(Error::UnknownAccount)?)?;
    let target = match target::parse(place, job)? {
        Destination::Ready(target) => target,
        Destination::Shared { code, kind } => {
            let watch = app.state::<Watch>();
            let _using = watch.use_cookie().await;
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
    match target {
        Target::Place {
            place_id,
            job_id: None,
        } if shuffle => {
            let servers = open_servers(app, place_id, user_ids.len()).await?;
            for (user_id, job_id) in user_ids.iter().zip(picks(servers, user_ids.len())) {
                enqueue(app, &[*user_id], &Target::Place { place_id, job_id })?;
            }
        }
        target => enqueue(app, user_ids, &target)?,
    }
    let _ = app.state::<Prefs>().remember(link);
    Ok(())
}

async fn open_servers<R: Runtime>(
    app: &AppHandle<R>,
    place_id: u64,
    enough: usize,
) -> Result<Vec<Server>> {
    let mut open = Vec::new();
    let mut cursor: Option<String> = None;
    let mut waited = false;
    loop {
        let ask = ServerQuery {
            place_id,
            fullest: true,
            with_full: false,
            cursor: cursor.as_deref(),
        };
        match servers::page(app, &ask).await {
            Ok(page) => {
                open.extend(page.servers);
                cursor = page.next;
            }
            Err(_) if !open.is_empty() => break,
            Err(error) => {
                let wait = servers::wait_of(&error).filter(|_| !waited);
                sleep(wait.ok_or(error)?).await;
                waited = true;
                continue;
            }
        }
        if cursor.is_none() || open.len() >= enough {
            break;
        }
    }
    Ok(open)
}

fn picks(mut servers: Vec<Server>, count: usize) -> Vec<Option<String>> {
    // the list is a little old, so a server with one slot left is often full by now
    if servers.iter().any(|it| it.playing + 1 < it.most) {
        servers.retain(|it| it.playing + 1 < it.most);
    }
    servers.shuffle(&mut rand::rng());
    let ids: Vec<String> = servers.into_iter().map(|it| it.job_id).collect();
    match ids.is_empty() {
        true => vec![None; count],
        false => ids.into_iter().cycle().take(count).map(Some).collect(),
    }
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
    let watch = app.state::<Watch>();
    let using = watch.use_cookie().await;
    let presence = roblox.presence(&mut cookie, user_id).await;
    keep_cookie(app, &first, cookie)?;
    drop(using);
    if presence.is_ok_and(|presence| !presence.is_playing()) {
        return Err(Error::NotInGame(username.to_owned()));
    }
    enqueue(app, user_ids, &Target::User(user_id))
}

pub fn enqueue<R: Runtime>(app: &AppHandle<R>, user_ids: &[u64], target: &Target) -> Result<()> {
    if !launch::installed() {
        return Err(Error::RobloxMissing);
    }
    app.state::<Watch>().wants(user_ids, target);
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
            let who = journal::who(progress.user_id);
            let why = progress.message.as_deref().unwrap_or_default();
            journal::note(format!("{who} {} {why}", progress.state.name()).trim_end());
            let _ = reporter.emit_to("main", "launch", progress);
        },
    )
}

async fn launch<R: Runtime>(
    app: AppHandle<R>,
    user_id: u64,
    target: Target,
) -> Result<Option<String>> {
    let watch = app.state::<Watch>();
    let _using = watch.use_cookie().await;
    let account = app.state::<Store>().get_in_memory(user_id)?;
    let settings = app.state::<Prefs>().settings();
    app.state::<Locks>().set(settings.multi);
    let mut cookie = account.cookie.clone();
    let ticket = app.state::<Roblox>().ticket(&mut cookie).await;
    keep_cookie(&app, &account, cookie)?;
    let ticket = ticket?;

    watch.launching();
    app.state::<SignInFiles>().hold(settings.multi);
    let close_old = settings.close_old || watch.is_dropped(user_id);
    let folder = roblox_folder(&app)?;
    let limit = settings.limit_fps.then_some(settings.fps);
    let extra = launch::Extra::read(&settings.launch_arguments)?;
    let started = tauri::async_runtime::spawn_blocking(move || {
        if close_old {
            instance::close(|client| client.tracker_id == account.tracker_id);
        }
        let fps = limit.map(|cap| fps::apply(&folder, cap));
        launch::start(&ticket, &target, account.tracker_id, &extra).map(|()| fps)
    });
    let fps = started.await??;
    app.state::<Store>()
        .edit_in_memory(user_id, |account| account.last_used = now())?;
    Ok(match fps {
        Some(Err(error)) => Some(format!("FPS not set: {error}")),
        _ => None,
    })
}

pub fn roblox_folder<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf> {
    #[cfg(debug_assertions)]
    if let Some(folder) = std::env::var_os("CHECK_ROBLOX_FOLDER") {
        return Ok(folder.into());
    }
    Ok(app.path().local_data_dir()?.join("Roblox"))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

pub fn keep_cookie<R: Runtime>(
    app: &AppHandle<R>,
    account: &Account,
    cookie: String,
) -> Result<()> {
    if cookie == account.cookie {
        return Ok(());
    }
    let store = app.state::<Store>();
    store.edit_in_memory(account.user_id, |saved| {
        if saved.cookie == account.cookie {
            saved.cookie = cookie;
        }
    })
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
    let watch = app.state::<Watch>();
    let _using = watch.use_cookie().await;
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn server(id: u32, playing: u32) -> Server {
        Server {
            job_id: id.to_string(),
            playing,
            most: 10,
            ping: None,
            players: Vec::new(),
        }
    }

    #[test]
    fn every_account_gets_its_own_random_server_while_there_are_enough() {
        let servers: Vec<Server> = (0..20).map(|id| server(id, id % 10)).collect();
        let picked = picks(servers, 18);
        let different: HashSet<_> = picked.iter().flatten().collect();
        assert_eq!(different.len(), 18);
        assert!(!different.iter().any(|id| id.ends_with('9')));
    }

    #[test]
    fn few_or_no_servers_still_work() {
        assert_eq!(picks(vec![server(1, 9)], 2), vec![Some("1".to_owned()); 2]);
        assert_eq!(picks(Vec::new(), 2), [None, None]);
    }
}
