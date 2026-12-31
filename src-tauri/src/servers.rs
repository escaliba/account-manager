use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::time::sleep;

use crate::actions::keep_cookie;
use crate::error::{Error, Result};
use crate::journal;
use crate::roblox::{FACES_PER_REQUEST, Face, Roblox, Server, ServerPage, ServerQuery};
use crate::store::{Account, Store};
use crate::target::is_job_id;
use crate::watch::Watch;

const USUAL_WAIT: Duration = Duration::from_secs(30);
const LOOK_UP: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Search(AtomicU64);

impl Search {
    fn begin(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn is_on(&self, turn: u64) -> bool {
        self.0.load(Ordering::Relaxed) == turn
    }

    pub fn stop(&self) {
        self.begin();
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Found {
    Here {
        place_id: u64,
        game: Option<String>,
        server: Server,
        sure: bool,
    },
    Nowhere {
        looked: usize,
    },
    Hidden,
    Stopped,
}

#[derive(Clone, Serialize)]
struct Looking {
    looked: usize,
    wait: Option<u64>,
}

pub async fn page<R: Runtime>(app: &AppHandle<R>, ask: &ServerQuery<'_>) -> Result<ServerPage> {
    let public = app.state::<Roblox>().servers(ask, None).await;
    // without a login Roblox only gives three lists a minute
    let (Err(Error::RateLimited(_) | Error::SignedOut), Some(account)) =
        (&public, reader(app, &[]))
    else {
        return public;
    };
    match signed_page(app, &account, ask).await {
        Err(Error::SignedOut) => public,
        signed => signed,
    }
}

async fn signed_page<R: Runtime>(
    app: &AppHandle<R>,
    account: &Account,
    ask: &ServerQuery<'_>,
) -> Result<ServerPage> {
    let watch = app.state::<Watch>();
    let _using = watch.use_cookie().await;
    let mut cookie = latest(app, account);
    let roblox = app.state::<Roblox>();
    let page = roblox.servers(ask, Some(&mut cookie)).await;
    keep_cookie(app, account, cookie)?;
    page
}

fn reader<R: Runtime>(app: &AppHandle<R>, wanted: &[u64]) -> Option<Account> {
    let watch = app.state::<Watch>();
    let mut accounts = app.state::<Store>().all().unwrap_or_default();
    accounts.retain(|it| !watch.is_signed_out(it.user_id));
    let first = accounts.iter().position(|it| wanted.contains(&it.user_id));
    (!accounts.is_empty()).then(|| accounts.swap_remove(first.unwrap_or(0)))
}

fn latest<R: Runtime>(app: &AppHandle<R>, account: &Account) -> String {
    let now = app.state::<Store>().get_in_memory(account.user_id);
    now.map_or_else(|_| account.cookie.clone(), |now| now.cookie)
}

pub fn wait_of(error: &Error) -> Option<Duration> {
    match error {
        // Roblox counts whole seconds and is still busy in the last one
        Error::RateLimited(wait) => Some(wait.unwrap_or(USUAL_WAIT) + Duration::from_secs(1)),
        _ => None,
    }
}

fn report<R: Runtime>(app: &AppHandle<R>, looked: usize, wait: Option<Duration>) {
    let wait = wait.map(|it| it.as_secs());
    let _ = app.emit_to("main", "search", Looking { looked, wait });
}

async fn rest<R: Runtime>(
    app: &AppHandle<R>,
    turn: u64,
    looked: usize,
    error: Error,
) -> Result<()> {
    let wait = wait_of(&error).ok_or(error)?;
    report(app, looked, Some(wait));
    let end = Instant::now() + wait;
    while Instant::now() < end && app.state::<Search>().is_on(turn) {
        sleep(LOOK_UP).await;
    }
    report(app, looked, None);
    Ok(())
}

pub async fn find<R: Runtime>(
    app: &AppHandle<R>,
    user_ids: &[u64],
    place_id: u64,
    username: &str,
) -> Result<Found> {
    let turn = app.state::<Search>().begin();
    let username = username.trim().trim_start_matches('@');
    let account = reader(app, user_ids).ok_or(Error::NeedsLogin)?;
    let (roblox, watch) = (app.state::<Roblox>(), app.state::<Watch>());
    let user_id = roblox.user_id(username).await?;

    let using = watch.use_cookie().await;
    let mut cookie = latest(app, &account);
    let presence = roblox.presence(&mut cookie, user_id).await;
    let face = roblox.faces(&mut cookie, &[Face::User(user_id)]).await;
    keep_cookie(app, &account, cookie)?;
    drop(using);

    if let Ok(presence) = &presence
        && let Some(job_id) = presence.job_id.clone().filter(|job| is_job_id(job))
    {
        let same = [presence.place_id, presence.root_place_id].contains(&Some(place_id));
        return Ok(Found::Here {
            place_id: presence.place_id.unwrap_or(place_id),
            game: presence.game().filter(|_| !same),
            server: Server {
                job_id,
                playing: 0,
                most: 0,
                ping: None,
                players: Vec::new(),
            },
            sure: true,
        });
    }
    let face = face?.pop().flatten().ok_or(Error::NoFace)?;
    scan(app, turn, &account, place_id, &face).await
}

async fn scan<R: Runtime>(
    app: &AppHandle<R>,
    turn: u64,
    account: &Account,
    place_id: u64,
    face: &str,
) -> Result<Found> {
    let search = app.state::<Search>();
    let (mut looked, mut shown) = (0, 0);
    let mut cursor: Option<String> = None;
    loop {
        report(app, looked, None);
        let ask = ServerQuery {
            place_id,
            fullest: true,
            with_full: true,
            cursor: cursor.as_deref(),
        };
        let page = loop {
            if !search.is_on(turn) {
                return Ok(Found::Stopped);
            }
            match signed_page(app, account, &ask).await {
                Ok(page) => break page,
                Err(error) => rest(app, turn, looked, error).await?,
            }
        };
        let players: Vec<(usize, &str)> = page
            .servers
            .iter()
            .enumerate()
            .flat_map(|(at, server)| server.players.iter().map(move |it| (at, it.as_str())))
            .collect();
        for some in players.chunks(FACES_PER_REQUEST) {
            let at = loop {
                if !search.is_on(turn) {
                    return Ok(Found::Stopped);
                }
                match same_face(app, account, some, face).await {
                    Ok(at) => break at,
                    Err(error) => rest(app, turn, looked, error).await?,
                }
            };
            if let Some(at) = at {
                journal::note(format!("Player search: found after {looked} servers"));
                return Ok(Found::Here {
                    place_id,
                    game: None,
                    server: page.servers[at].clone(),
                    sure: false,
                });
            }
        }
        looked += page.servers.len();
        shown += players.len();
        let crowded = page.servers.iter().any(|it| it.playing > 0);
        cursor = page.next;
        if cursor.is_none() || shown == 0 && crowded {
            journal::note(format!(
                "Player search: Roblox showed {shown} players in {looked} servers"
            ));
            return Ok(match shown == 0 && crowded {
                true => Found::Hidden,
                false => Found::Nowhere { looked },
            });
        }
    }
}

async fn same_face<R: Runtime>(
    app: &AppHandle<R>,
    account: &Account,
    players: &[(usize, &str)],
    face: &str,
) -> Result<Option<usize>> {
    let watch = app.state::<Watch>();
    let _using = watch.use_cookie().await;
    let mut cookie = latest(app, account);
    let whose: Vec<Face> = players.iter().map(|(_, it)| Face::Player(it)).collect();
    let faces = app.state::<Roblox>().faces(&mut cookie, &whose).await;
    keep_cookie(app, account, cookie)?;
    let at = faces?.iter().position(|it| it.as_deref() == Some(face));
    Ok(at.map(|at| players[at].0))
}
