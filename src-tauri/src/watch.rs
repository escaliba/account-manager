use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::async_runtime::{spawn, spawn_blocking};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::{Notify, RwLock, RwLockReadGuard, RwLockWriteGuard};
use tokio::time::{sleep, timeout};

use crate::actions;
use crate::error::{Error, Result};
use crate::instance::{self, Client};
use crate::journal;
use crate::locking;
use crate::prefs::Prefs;
use crate::queue::Queue;
use crate::roblox::{Presence, Roblox};
use crate::session::{Dropped, Follower};
use crate::signin::SignInFiles;
use crate::store::{Account, Store};
use crate::target::Target;
use crate::titles::Titles;

const TICK: Duration = Duration::from_secs(2);
const LOOK_EVERY: Duration = Duration::from_secs(30);
const LOOKS_AT_ONCE: usize = 4;
const QUICK_LOOK: Duration = Duration::from_secs(6);
const LOOK_LASTS: Duration = Duration::from_secs(300);
const STARTING: Duration = Duration::from_secs(60);
const STILL_LISTED: Duration = Duration::from_secs(120);
const LONG_STAY: Duration = Duration::from_secs(600);
const JOIN_TIME: Duration = Duration::from_secs(90);
const ASK_AGAIN: Duration = Duration::from_secs(15);
const WAITS: [Duration; 5] = [
    Duration::from_secs(5),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Unknown,
    Offline,
    Online,
    Playing,
    Studio,
}

#[derive(Debug, Serialize)]
pub struct Live {
    state: State,
    game: Option<String>,
    job_id: Option<String>,
    here: bool,
    note: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Busy {
    pub user_id: u64,
    game: Option<String>,
    sure: bool,
}

#[derive(Debug, PartialEq)]
enum Whereabouts {
    NotPlaying,
    Here,
    Elsewhere,
    Unknown,
}

struct Following {
    process_id: u32,
    since: Instant,
    follower: Follower,
}

#[derive(Default)]
struct Known {
    presence: Option<(Presence, Instant)>,
    signed_out: bool,
    client: Option<Following>,
    left: Option<(String, Instant)>,
    target: Option<Target>,
    tries: usize,
    not_before: Option<Instant>,
    logged: (Option<u32>, Option<Dropped>),
}

impl Known {
    fn follow(&mut self, client: Option<&Client>, logs: &Path, account: &Account, now: Instant) {
        let process_id = client.map(|client| client.process_id);
        if let Some(old) = self
            .client
            .take_if(|old| Some(old.process_id) != process_id)
        {
            self.left = old.follower.session.job_id.map(|job_id| (job_id, now));
        }
        let Some(client) = client else { return };
        let following = self.client.get_or_insert_with(|| Following {
            process_id: client.process_id,
            since: now,
            follower: Follower::default(),
        });
        following
            .follower
            .update(logs, client.started, account.tracker_id, account.user_id);
        let session = &following.follower.session;
        let settled = |joined_at| now >= joined_at + LONG_STAY;
        if session.is_playing() && session.joined_at.is_some_and(settled) {
            self.tries = 0;
        }
    }

    fn log_changes(&mut self, user_id: u64, now: Instant) {
        let client = self.client.as_ref().map(|client| client.process_id);
        let dropped = self.dropped(now).map(|(why, _)| why);
        let who = journal::who(user_id);
        if client != self.logged.0 {
            journal::note(match client {
                Some(process_id) => format!("{who} has Roblox open, process {process_id}"),
                None => format!("{who} has closed Roblox"),
            });
        }
        if let Some(why) = dropped.filter(|_| dropped != self.logged.1) {
            journal::note(format!("{who} was disconnected: {why:?}"));
        }
        self.logged = (client, dropped);
    }

    fn whereabouts(&self, presence: &Presence, now: Instant) -> Whereabouts {
        if !presence.is_playing() {
            return Whereabouts::NotPlaying;
        }
        let ours = match (&self.client, &self.left) {
            (Some(client), _) => client.follower.session.job_id.as_ref(),
            (None, Some((job_id, left_at))) if now < *left_at + STILL_LISTED => Some(job_id),
            _ => None,
        };
        match (&presence.job_id, ours) {
            (Some(theirs), Some(ours)) if theirs == ours => Whereabouts::Here,
            (None, Some(_)) => Whereabouts::Unknown,
            (_, None) if self.client.is_some() => Whereabouts::Unknown,
            _ => Whereabouts::Elsewhere,
        }
    }

    fn dropped(&self, now: Instant) -> Option<(Dropped, Instant)> {
        let client = self.client.as_ref()?;
        let stuck = client.since + JOIN_TIME;
        let never_joined = client.follower.session.job_id.is_none() && client.follower.has_log();
        client.follower.session.dropped(now).or_else(|| {
            (self.tries > 0 && never_joined && now >= stuck).then_some((Dropped::Lost, stuck))
        })
    }

    fn may_rejoin(&self, why: Dropped) -> bool {
        why < Dropped::Kicked && self.target.is_some() && self.tries < WAITS.len()
    }

    fn is_due(&self, now: Instant) -> bool {
        self.dropped(now).is_some_and(|(why, since)| {
            self.may_rejoin(why)
                && now >= since + WAITS[self.tries]
                && self.not_before.is_none_or(|at| now >= at)
        })
    }

    fn rejoin(&mut self, presence: &Presence, now: Instant) -> Option<Target> {
        if !self.is_due(now) {
            return None;
        }
        let (why, since) = self.dropped(now)?;
        self.not_before = Some(now + ASK_AGAIN);
        match self.whereabouts(presence, now) {
            Whereabouts::NotPlaying | Whereabouts::Here => {}
            Whereabouts::Elsewhere if now >= since + STILL_LISTED => {
                self.client.as_mut()?.follower.session.taken_elsewhere(now);
                return None;
            }
            Whereabouts::Elsewhere | Whereabouts::Unknown => return None,
        }
        let first_try = self.tries == 0 && why == Dropped::Lost;
        self.tries += 1;
        let session = &self.client.as_ref()?.follower.session;
        Some(match self.target.clone()? {
            Target::Place { place_id, .. } => Target::Place {
                place_id,
                job_id: session
                    .job_id
                    .clone()
                    .filter(|_| first_try && session.place_id == Some(place_id)),
            },
            target => target,
        })
    }

    fn live(&self, now: Instant, rejoins: bool) -> Live {
        let session = self.client.as_ref().map(|it| &it.follower.session);
        let playing_here = session.is_some_and(|session| session.is_playing());
        let seen = self
            .presence
            .as_ref()
            .filter(|(_, at)| now < *at + LOOK_LASTS)
            .map(|(presence, _)| presence);
        let state = match seen {
            _ if playing_here => State::Playing,
            Some(presence) if presence.is_playing() => match self.whereabouts(presence, now) {
                Whereabouts::Here => State::Offline,
                _ => State::Playing,
            },
            Some(presence) if presence.in_studio() => State::Studio,
            Some(presence) if presence.is_online() => State::Online,
            Some(_) => State::Offline,
            None => State::Unknown,
        };
        let playing = seen.filter(|it| state == State::Playing && it.is_playing());
        let note = match self.dropped(now) {
            _ if self.signed_out => Some("Signed out"),
            Some((Dropped::Elsewhere, _)) => Some("Opened elsewhere"),
            Some((Dropped::Kicked, _)) => Some("Kicked"),
            Some((why, _)) if rejoins && self.may_rejoin(why) => Some("Disconnected, rejoining"),
            Some(_) => Some("Disconnected"),
            None => None,
        };
        Live {
            state,
            game: playing.and_then(Presence::game),
            job_id: match playing_here {
                true => session.and_then(|session| session.job_id.clone()),
                false => playing.and_then(|presence| presence.job_id.clone()),
            },
            here: playing_here
                || self.client.is_some()
                    && seen.is_none_or(|it| self.whereabouts(it, now) != Whereabouts::Elsewhere),
            note,
        }
    }
}

#[derive(Clone)]
struct Names {
    hidden: bool,
    order: Vec<u64>,
}

#[derive(Default)]
pub struct Watch {
    known: Mutex<HashMap<u64, Known>>,
    titles: Mutex<Titles>,
    launched_at: Mutex<Option<Instant>>,
    cookies: RwLock<()>,
    look_now: Notify,
    names: Mutex<Option<Names>>,
    named_as_hidden: Mutex<Option<bool>>,
    open: Mutex<Vec<Client>>,
    used_at: Mutex<Option<Instant>>,
}

impl Watch {
    pub fn wants(&self, user_ids: &[u64], target: &Target) {
        let mut known = held(&self.known);
        for user_id in user_ids {
            let person = known.entry(*user_id).or_default();
            person.target = Some(target.clone());
            person.tries = 0;
            person.not_before = None;
        }
    }

    pub fn logged_in(&self, user_id: u64) {
        let mut known = held(&self.known);
        let person = known.entry(user_id).or_default();
        person.signed_out = false;
        person.presence = None;
        person.tries = 0;
        person.not_before = None;
    }

    pub fn launching(&self) {
        *held(&self.launched_at) = Some(Instant::now());
    }

    pub fn is_starting(&self, now: Instant) -> bool {
        held(&self.launched_at).is_some_and(|at| now < at + STARTING)
    }

    pub fn open(&self) -> Vec<Client> {
        held(&self.open).clone()
    }

    pub fn closed(&self, process_ids: &[u32]) {
        held(&self.open).retain(|client| !process_ids.contains(&client.process_id));
    }

    pub fn used(&self) {
        *held(&self.used_at) = Some(Instant::now());
    }

    pub fn unused_for(&self, now: Instant) -> Duration {
        now.saturating_duration_since(*held(&self.used_at).get_or_insert(now))
    }

    pub fn is_dropped(&self, user_id: u64) -> bool {
        held(&self.known)
            .get(&user_id)
            .is_some_and(|person| person.dropped(Instant::now()).is_some())
    }

    pub fn is_signed_out(&self, user_id: u64) -> bool {
        held(&self.known)
            .get(&user_id)
            .is_some_and(|person| person.signed_out)
    }

    pub fn live(&self, rejoins: bool, readable: &HashSet<u64>) -> HashMap<u64, Live> {
        let now = Instant::now();
        held(&self.known)
            .iter()
            .filter(|(user_id, _)| readable.contains(user_id))
            .map(|(user_id, person)| (*user_id, person.live(now, rejoins)))
            .collect()
    }

    pub fn hide_names(&self, hidden: bool, order: Vec<u64>) {
        *held(&self.names) = Some(Names { hidden, order });
    }

    pub fn look_soon(&self) {
        self.look_now.notify_one();
    }

    pub async fn use_cookie(&self) -> RwLockReadGuard<'_, ()> {
        self.cookies.read().await
    }

    pub fn no_cookie_in_use(&self) -> Option<RwLockWriteGuard<'_, ()>> {
        self.cookies.try_write().ok()
    }

    pub fn forget_presence(&self, user_ids: &[u64]) {
        let mut known = held(&self.known);
        for user_id in user_ids {
            if let Some(person) = known.get_mut(user_id) {
                person.presence = None;
            }
        }
    }
}

fn held<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

pub async fn run<R: Runtime>(app: AppHandle<R>) {
    let looks = async {
        loop {
            // nobody sees the dots of a minimized window, and joining asks again anyway
            let wait = match is_minimized(&app) {
                true => TICK,
                false => LOOK_EVERY.max(Duration::from_secs(look(&app).await as u64)),
            };
            let _ = timeout(wait, app.state::<Watch>().look_now.notified()).await;
        }
    };
    let ticks = async {
        loop {
            let handle = app.clone();
            let due = spawn_blocking(move || tick(&handle)).await;
            for user_id in due.unwrap_or_default() {
                rejoin(&app, user_id).await;
            }
            sleep(TICK).await;
        }
    };
    tokio::join!(looks, ticks);
}

fn is_minimized<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window("main")
        .is_some_and(|window| window.is_minimized().unwrap_or(false))
}

fn tick<R: Runtime>(app: &AppHandle<R>) -> Vec<u64> {
    let now = Instant::now();
    let watch = app.state::<Watch>();
    let settings = app.state::<Prefs>().settings();
    let clients = instance::clients();
    held(&watch.open).clone_from(&clients);
    app.state::<SignInFiles>()
        .hold(settings.multi && (watch.is_starting(now) || !clients.is_empty()));
    locking::lock_if_unused(app, &settings, &clients);
    locking::settle(app, &clients);

    let Ok(folder) = actions::roblox_folder(app) else {
        return Vec::new();
    };
    let logs = folder.join("logs");
    let (accounts, locked) = {
        let store = app.state::<Store>();
        (store.in_memory(), store.is_locked())
    };
    let names = held(&watch.names).clone().filter(|_| settings.name_windows);
    let hidden = names.as_ref().map(|it| it.hidden);
    let same_names = std::mem::replace(&mut *held(&watch.named_as_hidden), hidden) == hidden;
    let mut titles = match locked && same_names {
        true => held(&watch.titles).given_to(&clients),
        false => HashMap::new(),
    };
    let mut due = Vec::new();
    let mut known = held(&watch.known);
    if !locked {
        known.retain(|user_id, _| accounts.iter().any(|it| it.user_id == *user_id));
    }
    for account in &accounts {
        let own = clients
            .iter()
            .filter(|client| client.tracker_id == account.tracker_id);
        if let Some(names) = &names {
            let title = names.title(account);
            titles.extend(own.clone().map(|it| (it.process_id, title.clone())));
        }
        let person = known.entry(account.user_id).or_default();
        person.follow(own.max_by_key(|it| it.started), &logs, account, now);
        person.log_changes(account.user_id, now);
        if settings.rejoin && person.is_due(now) {
            due.push(account.user_id);
        }
    }
    drop(known);
    held(&watch.titles).apply(&titles);
    due
}

impl Names {
    fn title(&self, account: &Account) -> String {
        if !self.hidden {
            return account.username.clone();
        }
        if !account.alias.is_empty() {
            return account.alias.clone();
        }
        match self.order.iter().position(|id| *id == account.user_id) {
            Some(place) => format!("Account {}", place + 1),
            None => "Account".into(),
        }
    }
}

async fn rejoin<R: Runtime>(app: &AppHandle<R>, user_id: u64) {
    let queue = app.state::<Queue>();
    if queue.has(user_id) {
        return;
    }
    let presence = ask(app, user_id).await;
    let watch = app.state::<Watch>();
    let target = match (held(&watch.known).get_mut(&user_id), presence) {
        (Some(person), Ok(presence)) => person.rejoin(&presence, Instant::now()),
        (Some(person), Err(_)) => {
            person.not_before = Some(Instant::now() + ASK_AGAIN);
            None
        }
        _ => None,
    };
    if let Some(target) = target {
        journal::note(format!("{} rejoins", journal::who(user_id)));
        queue.add(&[user_id], &target);
    }
}

async fn look<R: Runtime>(app: &AppHandle<R>) -> usize {
    let accounts = app.state::<Store>().all().unwrap_or_default();
    for batch in accounts.chunks(LOOKS_AT_ONCE) {
        let looks: Vec<_> = batch
            .iter()
            .map(|account| {
                let (app, user_id) = (app.clone(), account.user_id);
                spawn(async move { ask(&app, user_id).await })
            })
            .collect();
        for look in looks {
            let _ = look.await;
        }
    }
    accounts.len()
}

async fn ask<R: Runtime>(app: &AppHandle<R>, user_id: u64) -> Result<Presence> {
    let watch = app.state::<Watch>();
    let _using = watch.use_cookie().await;
    let account = app.state::<Store>().get_in_memory(user_id)?;
    let mut cookie = account.cookie.clone();
    let found = app.state::<Roblox>().presence(&mut cookie, user_id).await;
    let kept = actions::keep_cookie(app, &account, cookie.clone());
    // a login that finished meanwhile knows better than this answer to the old cookie
    let now = app.state::<Store>().get_in_memory(user_id);
    if now.is_ok_and(|now| now.cookie != cookie) {
        return found;
    }
    let mut known = held(&watch.known);
    let person = known.entry(user_id).or_default();
    match &found {
        Ok(presence) => {
            person.presence = Some((presence.clone(), Instant::now()));
            person.signed_out = false;
        }
        Err(Error::SignedOut) => {
            person.presence = None;
            if !person.signed_out {
                journal::note(format!("{} is signed out", journal::who(user_id)));
            }
            person.signed_out = true;
        }
        Err(_) => {}
    }
    kept?;
    found
}

pub async fn busy<R: Runtime>(app: &AppHandle<R>, user_ids: &[u64]) -> Vec<Busy> {
    let mut busy = Vec::new();
    for batch in user_ids.chunks(LOOKS_AT_ONCE) {
        let looks: Vec<_> = batch
            .iter()
            .map(|&user_id| {
                let app = app.clone();
                (user_id, spawn(async move { ask(&app, user_id).await }))
            })
            .collect();
        for (user_id, look) in looks {
            let answer = timeout(QUICK_LOOK, look).await;
            let known = app.state::<Watch>();
            let known = held(&known.known);
            busy.extend(match answer {
                Ok(Ok(Ok(presence))) => taken(known.get(&user_id), &presence).then(|| Busy {
                    user_id,
                    game: presence.game(),
                    sure: true,
                }),
                Ok(Ok(Err(Error::SignedOut | Error::UnknownAccount | Error::Locked))) => None,
                _ => Some(Busy {
                    user_id,
                    game: None,
                    sure: false,
                }),
            });
        }
    }
    busy
}

fn taken(person: Option<&Known>, presence: &Presence) -> bool {
    let Some(person) = person else {
        return presence.is_playing();
    };
    match person.whereabouts(presence, Instant::now()) {
        Whereabouts::Elsewhere => true,
        Whereabouts::Unknown => person.client.is_none(),
        Whereabouts::NotPlaying | Whereabouts::Here => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::time::SystemTime;

    const JOB: &str = "0d6c3f4e-5b2a-4c1d-9e8f-7a6b5c4d3e2f";
    const OTHER: &str = "aaaaaaaa-5b2a-4c1d-9e8f-7a6b5c4d3e2f";
    const LOST: &str = "[FLog::Network] Sending disconnect with reason: 277";

    struct Scene {
        folder: tempfile::TempDir,
        account: Account,
        person: Known,
        now: Instant,
        launches: u32,
    }

    impl Scene {
        fn new() -> Self {
            let target = Target::Place {
                place_id: 1818,
                job_id: None,
            };
            Self {
                folder: tempfile::tempdir().unwrap(),
                account: Account {
                    user_id: 7,
                    username: "Name".into(),
                    tracker_id: 42,
                    ..Account::default()
                },
                person: Known {
                    target: Some(target),
                    ..Known::default()
                },
                now: Instant::now(),
                launches: 0,
            }
        }

        fn playing(lines: &[&str]) -> Self {
            let mut scene = Self::new();
            scene.launch();
            scene.log(&[&format!(
                "[FLog::Output] ! Joining game '{JOB}' place 1818 at 1.2.3.4"
            )]);
            scene.log(lines);
            scene
        }

        fn launch(&mut self) {
            std::thread::sleep(Duration::from_millis(30));
            self.launches += 1;
            self.log(&["[FLog::LogWin32BTId] App, web launch, websiteBTId is 42"]);
        }

        fn log(&mut self, lines: &[&str]) {
            let name = format!("0.7_Player_{}_last.log", self.launches);
            let path = self.folder.path().join(name);
            let mut file = fs::File::options()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap();
            for line in lines {
                writeln!(file, "2026 {line}").unwrap();
            }
            let client = Client {
                process_id: self.launches,
                tracker_id: 42,
                started: fs::metadata(&path).unwrap().created().unwrap(),
            };
            self.follow(Some(client));
        }

        fn follow(&mut self, client: Option<Client>) {
            let folder = self.folder.path().to_owned();
            self.person
                .follow(client.as_ref(), &folder, &self.account, self.now);
        }

        fn wait(&mut self, seconds: u64) {
            self.now += Duration::from_secs(seconds);
        }

        fn note(&self) -> Option<&'static str> {
            self.person.live(self.now, true).note
        }
    }

    fn presence(kind: u8, job_id: Option<&str>) -> Presence {
        Presence {
            kind,
            last_location: "Crossroads".into(),
            job_id: job_id.map(str::to_owned),
            place_id: None,
            root_place_id: None,
        }
    }

    fn nowhere() -> Presence {
        presence(0, None)
    }

    #[test]
    fn asks_only_about_games_that_are_not_on_this_pc() {
        let friend = presence(2, Some(OTHER));
        let own = presence(2, Some(JOB));
        assert!(taken(None, &friend));
        assert!(!taken(None, &presence(1, None)));
        assert!(!taken(None, &presence(3, None)));

        let mut scene = Scene::playing(&[]);
        assert!(!taken(Some(&scene.person), &own));
        assert!(taken(Some(&scene.person), &friend));
        scene.follow(None);
        assert!(!taken(Some(&scene.person), &own));
        assert!(taken(Some(&scene.person), &friend));
        scene.wait(200);
        let later = scene.person.whereabouts(&own, scene.now);
        assert_eq!(later, Whereabouts::Elsewhere);
    }

    #[test]
    fn rejoins_the_same_server_first_and_any_server_after() {
        let mut scene = Scene::playing(&[LOST]);
        assert!(!scene.person.is_due(scene.now));
        scene.wait(6);
        assert_eq!(scene.note(), Some("Disconnected, rejoining"));
        let first = scene.person.rejoin(&presence(2, Some(JOB)), scene.now);
        let place = |job_id: Option<&str>| {
            Some(Target::Place {
                place_id: 1818,
                job_id: job_id.map(str::to_owned),
            })
        };
        assert_eq!(first, place(Some(JOB)));
        assert_eq!(scene.person.rejoin(&nowhere(), scene.now), None);

        scene.launch();
        scene.log(&[LOST]);
        scene.wait(10);
        assert!(!scene.person.is_due(scene.now));
        scene.wait(10);
        assert_eq!(scene.person.rejoin(&nowhere(), scene.now), place(None));
    }

    #[test]
    fn never_pushes_out_someone_playing_elsewhere() {
        let mut scene = Scene::playing(&[LOST]);
        scene.wait(10);
        let friend = presence(2, Some(OTHER));
        assert_eq!(scene.person.rejoin(&friend, scene.now), None);
        assert_eq!(scene.person.tries, 0);
        scene.wait(130);
        assert_eq!(scene.person.rejoin(&friend, scene.now), None);
        assert_eq!(scene.note(), Some("Opened elsewhere"));
        scene.wait(3600);
        assert!(!scene.person.is_due(scene.now));

        let code = "[FLog::Network] Disconnection Notification. Reason: 273";
        let mut scene = Scene::playing(&[LOST, code]);
        scene.wait(3600);
        assert!(!scene.person.is_due(scene.now));
        assert_eq!(scene.note(), Some("Opened elsewhere"));
    }

    #[test]
    fn waits_while_it_is_unclear_who_is_playing() {
        let mut scene = Scene::playing(&[LOST]);
        scene.wait(10);
        let unclear = presence(2, None);
        assert_eq!(scene.person.rejoin(&unclear, scene.now), None);
        assert!(!scene.person.is_due(scene.now));
        scene.wait(20);
        assert!(scene.person.rejoin(&nowhere(), scene.now).is_some());
    }

    #[test]
    fn stays_out_after_a_kick_or_when_the_window_was_closed() {
        let mut scene = Scene::playing(&["[FLog::Network] Sending disconnect with reason: 267"]);
        scene.wait(3600);
        assert!(!scene.person.is_due(scene.now));
        assert_eq!(scene.note(), Some("Kicked"));

        let mut scene = Scene::playing(&[LOST]);
        scene.follow(None);
        scene.wait(3600);
        assert!(!scene.person.is_due(scene.now));
        assert_eq!(scene.note(), None);

        let mut scene = Scene::playing(&["[FLog::SingleSurfaceApp] leaveUGCGameInternal"]);
        scene.wait(3600);
        assert!(!scene.person.is_due(scene.now));
    }

    #[test]
    fn gives_up_after_a_few_tries_and_starts_over_after_a_long_stay() {
        let mut scene = Scene::playing(&[LOST]);
        for _ in WAITS {
            scene.wait(200);
            assert!(scene.person.rejoin(&nowhere(), scene.now).is_some());
            scene.launch();
            scene.log(&[LOST]);
        }
        scene.wait(3600);
        assert!(!scene.person.is_due(scene.now));
        assert_eq!(scene.note(), Some("Disconnected"));

        let mut scene = Scene::playing(&[]);
        scene.person.tries = 4;
        scene.wait(700);
        scene.log(&[]);
        assert_eq!(scene.person.tries, 0);
    }

    #[test]
    fn a_rejoin_that_never_gets_in_is_tried_again() {
        let mut scene = Scene::playing(&[LOST]);
        scene.wait(10);
        assert!(scene.person.rejoin(&nowhere(), scene.now).is_some());
        scene.launch();
        scene.wait(60);
        assert!(!scene.person.is_due(scene.now));
        scene.wait(60);
        assert!(scene.person.rejoin(&nowhere(), scene.now).is_some());

        let mut first_launch = Scene::new();
        first_launch.launch();
        first_launch.wait(600);
        assert!(!first_launch.person.is_due(first_launch.now));
    }

    #[test]
    fn shows_what_an_account_is_doing() {
        let mut scene = Scene::playing(&[]);
        let live = scene.person.live(scene.now, false);
        assert_eq!((live.state, live.here), (State::Playing, true));
        assert_eq!(live.job_id.as_deref(), Some(JOB));

        scene.person.presence = Some((presence(2, Some(JOB)), scene.now));
        scene.follow(None);
        let live = scene.person.live(scene.now, false);
        assert_eq!((live.state, live.here), (State::Offline, false));

        scene.person.presence = Some((presence(2, Some(OTHER)), scene.now));
        let live = scene.person.live(scene.now, false);
        assert_eq!((live.state, live.here), (State::Playing, false));
        assert_eq!(live.game.as_deref(), Some("Crossroads"));

        scene.wait(400);
        assert_eq!(scene.person.live(scene.now, false).state, State::Unknown);
        scene.person.presence = Some((nowhere(), scene.now));
        assert_eq!(scene.person.live(scene.now, false).state, State::Offline);
        scene.person.signed_out = true;
        assert_eq!(scene.note(), Some("Signed out"));
    }

    #[test]
    fn window_names_follow_the_hide_switch() {
        let mut account = Scene::new().account;
        let called = |account: &Account, hidden| {
            let order = vec![5, 6, 7];
            Names { hidden, order }.title(account)
        };
        assert_eq!(called(&account, false), "Name");
        assert_eq!(called(&account, true), "Account 3");
        account.alias = "druid".into();
        assert_eq!(called(&account, false), "Name");
        assert_eq!(called(&account, true), "druid");
    }

    #[test]
    fn an_older_client_is_dropped_for_the_newest() {
        let mut scene = Scene::playing(&[]);
        let started = SystemTime::now() + Duration::from_secs(60);
        scene.follow(Some(Client {
            process_id: 99,
            tracker_id: 42,
            started,
        }));
        assert_eq!(scene.person.client.as_ref().unwrap().process_id, 99);
        assert_eq!(scene.person.left.as_ref().unwrap().0, JOB);
    }

    #[test]
    fn logging_in_again_clears_signed_out_right_away() {
        let watch = Watch::default();
        let person = Known {
            signed_out: true,
            tries: 3,
            not_before: Some(Instant::now() + ASK_AGAIN),
            ..Known::default()
        };
        held(&watch.known).insert(7, person);
        let note = || watch.live(true, &HashSet::from([7]))[&7].note;
        assert_eq!(note(), Some("Signed out"));
        watch.logged_in(7);
        assert_eq!(note(), None);
        let known = held(&watch.known);
        assert!(known[&7].tries == 0 && known[&7].not_before.is_none());
    }
}
