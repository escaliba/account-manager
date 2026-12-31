mod actions;
mod add;
mod api;
mod backup;
mod browser;
mod clipboard;
mod dpapi;
mod error;
mod files;
mod folder;
mod fps;
mod grid;
mod hello;
mod import;
mod inside;
mod instance;
mod journal;
mod launch;
mod locking;
mod login;
mod pictures;
mod prefs;
mod queue;
mod ram;
mod roblox;
mod seal;
mod servers;
mod session;
mod shape;
mod signin;
mod store;
mod target;
mod theme;
mod titles;
mod update;
mod vault;
mod watch;
mod wipe;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tauri::async_runtime::{spawn, spawn_blocking};
use tauri::{AppHandle, Builder, Manager, RunEvent, Runtime, State, WebviewWindow, WindowEvent};
use tokio::time::sleep;
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
use windows::core::{HSTRING, h, w};

use api::Api;
use backup::{Picked, Restored};
use error::{Error, Result};
use inside::{Layout, Part};
use instance::Locks;
use journal::News;
use pictures::{Kind, Pictures};
use prefs::{Game, Prefs, Saved, Settings};
use queue::Queue;
use ram::{Outcome, Source, Waiting};
use roblox::{Roblox, Server, ServerQuery};
use servers::{Found, Search};
use shape::Resizes;
use signin::SignInFiles;
use store::{Account, LockView, Store};
use target::{Destination, Target};
use theme::{Looks, Theme};
use update::Updates;
use watch::{Busy, Live, Watch};

#[global_allocator]
static MEMORY: wipe::Wiping = wipe::Wiping;

#[derive(Serialize)]
struct AccountView {
    user_id: u64,
    username: String,
    display_name: String,
    alias: String,
    description: String,
    group: String,
    last_used: u64,
    has_password: bool,
}

impl From<Account> for AccountView {
    fn from(account: Account) -> Self {
        Self {
            group: account.group().to_owned(),
            user_id: account.user_id,
            username: account.username,
            display_name: account.display_name,
            alias: account.alias,
            description: account.description,
            last_used: account.last_used,
            has_password: !account.password.is_empty(),
        }
    }
}

#[derive(Serialize)]
struct GameView {
    text: String,
    place_id: Option<u64>,
    name: String,
    icon: Option<String>,
    players: Option<u64>,
    private: bool,
}

#[derive(Serialize)]
struct Games {
    favorites: Vec<GameView>,
    recent: Vec<GameView>,
}

#[derive(Serialize)]
struct ServerList {
    servers: Vec<Server>,
    next: Option<String>,
    wait: Option<u64>,
}

#[derive(Serialize)]
struct Status {
    multi: bool,
    ready: bool,
    clients: Vec<OpenClient>,
    api_port: Option<u16>,
    api_problem: Option<String>,
    live: HashMap<u64, Live>,
    update: Option<String>,
}

#[derive(Serialize)]
struct OpenClient {
    process_id: u32,
    user_id: Option<u64>,
    since: u64,
}

#[derive(Serialize)]
struct Listing {
    accounts: Vec<AccountView>,
    lock: LockView,
    layout: Layout,
}

#[derive(Serialize)]
struct Start {
    problem: Option<String>,
    #[serde(flatten)]
    listing: Listing,
    avatars: HashMap<u64, String>,
    games: Games,
    looks: Looks,
    updated: Option<String>,
}

#[derive(Serialize)]
struct Report {
    added: Vec<AccountView>,
    failed: Vec<add::Failure>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Detail {
    Username,
    Password,
    Login,
    Cookie,
    UserId,
    Profile,
}

impl Detail {
    fn is_secret(self) -> bool {
        matches!(self, Self::Password | Self::Login | Self::Cookie)
    }

    fn of(self, account: &Account) -> Option<String> {
        let password = || Some(account.password.as_str()).filter(|it| !it.is_empty());
        match self {
            Self::Password => password().map(str::to_owned),
            Self::Login => Some(format!("{}:{}", account.username, password()?)),
            Self::Cookie => Some(account.cookie.clone()),
            _ => self.of_locked(account.user_id, &account.username),
        }
    }

    fn of_locked(self, user_id: u64, username: &str) -> Option<String> {
        match self {
            Self::Username => Some(username.to_owned()),
            Self::UserId => Some(user_id.to_string()),
            Self::Profile => Some(format!("https://www.roblox.com/users/{user_id}/profile")),
            Self::Password | Self::Login | Self::Cookie => None,
        }
    }
}

fn details(store: &Store, user_ids: &[u64], what: Detail) -> Result<Vec<String>> {
    let mut accounts = store.all()?;
    accounts.retain(|account| user_ids.contains(&account.user_id));
    let open: HashSet<u64> = accounts.iter().map(|it| it.user_id).collect();
    let groups = store.lock_view().groups.into_iter();
    let locked = groups
        .flat_map(|group| group.accounts)
        .filter(|it| user_ids.contains(&it.user_id) && !open.contains(&it.user_id))
        .filter_map(|it| what.of_locked(it.user_id, &it.username));
    let lines = accounts.iter().filter_map(|account| what.of(account));
    Ok(lines.chain(locked).collect())
}

#[tauri::command(async)]
fn start(
    store: State<'_, Store>,
    prefs: State<'_, Prefs>,
    pictures: State<'_, Pictures>,
    updates: State<'_, Updates>,
) -> Start {
    let app_locked = store.lock_view().app_locked;
    let (listing, saved) = (list(&store), prefs.get());
    let problem = match (&listing, &saved) {
        (Err(error), _) | (_, Err(error)) => Some(error.to_string()),
        _ if store.restored() || prefs.restored() => {
            Some("Saved data was damaged, the last good copy is back".into())
        }
        _ => None,
    };
    Start {
        avatars: avatars(&store, &pictures),
        looks: prefs.looks(),
        updated: (!app_locked).then(|| updates.take_news()).flatten(),
        problem,
        listing: listing.unwrap_or_else(|_| Listing {
            accounts: Vec::new(),
            lock: store.lock_view(),
            layout: Layout::default(),
        }),
        games: show(&saved.unwrap_or_default(), &pictures.saved(Kind::Game)),
    }
}

fn list(store: &Store) -> Result<Listing> {
    let accounts = match store.all() {
        Err(Error::Locked) => Vec::new(),
        accounts => accounts?,
    };
    Ok(Listing {
        accounts: accounts.into_iter().map(AccountView::from).collect(),
        lock: store.lock_view(),
        layout: store.layout(),
    })
}

fn avatars(store: &Store, pictures: &Pictures) -> HashMap<u64, String> {
    let mut avatars = pictures.saved(Kind::Avatar);
    let mut shown = store.readable_ids();
    let groups = store.lock_view().groups.into_iter();
    shown.extend(groups.flat_map(|it| it.accounts).map(|it| it.user_id));
    avatars.retain(|user_id, _| shown.contains(user_id));
    avatars
}

#[tauri::command(async)]
fn unlock(store: State<'_, Store>, watch: State<'_, Watch>, password: String) -> Result<()> {
    watch.used();
    store.unlock(&password)?;
    watch.look_soon();
    Ok(())
}

#[tauri::command(async)]
fn has_hello() -> bool {
    hello::is_available()
}

#[tauri::command(async)]
fn use_hello(store: State<'_, Store>, wanted: bool) -> Result<bool> {
    let outcome = match wanted {
        true => store.use_hello(hello::sign_with_new_key),
        false => store.forget_hello().inspect(|()| hello::forget_key()),
    };
    unless_cancelled(outcome)
}

#[tauri::command(async)]
fn unlock_with_hello(store: State<'_, Store>, watch: State<'_, Watch>) -> Result<bool> {
    let opened = unless_cancelled(store.unlock_with_hello(hello::sign_with_saved_key))?;
    watch.used();
    watch.look_soon();
    Ok(opened)
}

fn unless_cancelled(outcome: Result<()>) -> Result<bool> {
    match outcome {
        Err(Error::HelloCancelled) => Ok(false),
        outcome => outcome.map(|()| true),
    }
}

#[tauri::command(async)]
fn set_layout(store: State<'_, Store>, layout: Layout) -> Result<()> {
    store.set_layout(layout)
}

#[tauri::command(async)]
fn lock<R: Runtime>(app: AppHandle<R>, only_groups: bool) -> Result<()> {
    let part = match only_groups {
        true => Part::Groups,
        false => Part::App,
    };
    locking::lock(&app, part, &instance::clients())
}

#[tauri::command]
fn in_use(watch: State<'_, Watch>) {
    watch.used();
}

#[tauri::command(async)]
fn lock_group(store: State<'_, Store>, group: String, wanted: bool) -> Result<()> {
    store.lock_group(&group, wanted)
}

#[tauri::command(async)]
fn lock_whole_app(store: State<'_, Store>, wanted: bool) -> Result<()> {
    store.lock_whole_app(wanted)
}

#[tauri::command(async)]
fn set_app_password(
    store: State<'_, Store>,
    current: String,
    new: String,
    whole_app: bool,
) -> Result<()> {
    let new = Some(new.as_str()).filter(|new| !new.is_empty());
    store.set_password(&current, new, whole_app)
}

#[tauri::command]
fn list_accounts(store: State<'_, Store>) -> Result<Listing> {
    list(&store)
}

#[tauri::command]
async fn add_account<R: Runtime>(app: AppHandle<R>) -> Result<AccountView> {
    let account = add::log_in(&app, None).await?;
    app.state::<Watch>().look_soon();
    Ok(account.into())
}

#[tauri::command]
async fn import_accounts<R: Runtime>(app: AppHandle<R>, text: String) -> Result<Report> {
    let report = add::import(&app, &text).await?;
    app.state::<Watch>().look_soon();
    Ok(Report {
        added: report.added.into_iter().map(AccountView::from).collect(),
        failed: report.failed,
    })
}

#[tauri::command(async)]
fn pick_ram<R: Runtime>(window: WebviewWindow<R>) -> Result<Option<Outcome>> {
    ram::pick(&window)
}

#[tauri::command(async)]
fn drop_ram<R: Runtime>(window: WebviewWindow<R>, file: Vec<u8>) -> Result<Outcome> {
    ram::add(&window, Source::dropped(file), None)
}

#[tauri::command(async)]
fn unlock_ram<R: Runtime>(window: WebviewWindow<R>, password: String) -> Result<Outcome> {
    ram::unlock(&window, &password)
}

#[tauri::command]
async fn refresh_avatars(
    store: State<'_, Store>,
    pictures: State<'_, Pictures>,
    roblox: State<'_, Roblox>,
) -> Result<HashMap<u64, String>> {
    let ids: Vec<u64> = store.all()?.iter().map(|saved| saved.user_id).collect();
    let current = roblox.avatars(&ids).await?;
    pictures.refresh(&roblox, Kind::Avatar, current).await?;
    Ok(avatars(&store, &pictures))
}

#[tauri::command(async)]
fn copy_from_accounts(store: State<'_, Store>, user_ids: Vec<u64>, what: Detail) -> Result<usize> {
    let lines = details(&store, &user_ids, what)?;
    if lines.is_empty() {
        return Err(Error::NoPassword);
    }
    clipboard::copy(&lines.join("\r\n"), what.is_secret()).map_err(Error::Clipboard)?;
    Ok(lines.len())
}

#[tauri::command(async)]
fn terminate(watch: State<'_, Watch>, process_ids: Vec<u32>) -> Result<usize> {
    let closed = instance::close(|client| process_ids.contains(&client.process_id));
    watch.closed(&closed);
    watch.look_soon();
    match closed.len() {
        0 => Err(Error::NotClosed),
        count => Ok(count),
    }
}

#[tauri::command(async)]
fn arrange_windows<R: Runtime>(window: WebviewWindow<R>, watch: State<'_, Watch>) -> Result<usize> {
    match grid::arrange(&watch.open(), HWND(window.hwnd()?.0)) {
        0 => Err(Error::NoWindows),
        count => Ok(count),
    }
}

#[tauri::command(async)]
fn minimize_windows(watch: State<'_, Watch>) -> Result<usize> {
    match grid::minimize(&watch.open()) {
        0 => Err(Error::NoWindows),
        count => Ok(count),
    }
}

#[tauri::command(async)]
fn copy_api_password(prefs: State<'_, Prefs>) -> Result<()> {
    clipboard::copy(&prefs.get()?.settings.api_password, true).map_err(Error::Clipboard)
}

#[tauri::command(async)]
fn read_clipboard() -> Option<String> {
    clipboard::read()
}

#[tauri::command]
fn edit_account(
    store: State<'_, Store>,
    user_id: u64,
    alias: String,
    description: String,
) -> Result<()> {
    store.edit(user_id, |account| {
        account.alias = alias.trim().to_owned();
        account.description = description.trim_end().to_owned();
    })
}

#[tauri::command]
fn move_accounts(
    store: State<'_, Store>,
    user_ids: Vec<u64>,
    group: String,
    before: Option<u64>,
) -> Result<()> {
    store.move_to(&user_ids, &group, before)
}

#[tauri::command]
fn remove_accounts(
    store: State<'_, Store>,
    pictures: State<'_, Pictures>,
    user_ids: Vec<u64>,
) -> Result<()> {
    store.remove(&user_ids)?;
    let _ = pictures.forget(Kind::Avatar, &user_ids);
    Ok(())
}

#[tauri::command]
async fn join<R: Runtime>(
    app: AppHandle<R>,
    user_ids: Vec<u64>,
    place: String,
    job: String,
    shuffle: bool,
    force: bool,
) -> Result<Vec<Busy>> {
    app.state::<Store>().check(&user_ids)?;
    let (free, busy) = free_and_busy(&app, user_ids, force).await;
    if !free.is_empty() {
        actions::join(&app, &free, &place, &job, shuffle).await?;
    }
    Ok(busy)
}

#[tauri::command]
async fn follow<R: Runtime>(
    app: AppHandle<R>,
    user_ids: Vec<u64>,
    username: String,
    force: bool,
) -> Result<Vec<Busy>> {
    app.state::<Store>().check(&user_ids)?;
    let (free, busy) = free_and_busy(&app, user_ids, force).await;
    if !free.is_empty() {
        actions::follow(&app, &free, &username).await?;
    }
    Ok(busy)
}

async fn free_and_busy<R: Runtime>(
    app: &AppHandle<R>,
    user_ids: Vec<u64>,
    force: bool,
) -> (Vec<u64>, Vec<Busy>) {
    if force {
        return (user_ids, Vec::new());
    }
    let busy = watch::busy(app, &user_ids).await;
    let free = user_ids
        .into_iter()
        .filter(|user_id| busy.iter().all(|it| it.user_id != *user_id))
        .collect();
    (free, busy)
}

#[tauri::command]
async fn servers<R: Runtime>(
    app: AppHandle<R>,
    place: String,
    fullest: bool,
    cursor: Option<String>,
) -> Result<ServerList> {
    let ask = ServerQuery {
        place_id: place_of(&place)?,
        fullest,
        with_full: false,
        cursor: cursor.as_deref(),
    };
    match servers::page(&app, &ask).await {
        Ok(page) => Ok(ServerList {
            servers: page.servers,
            next: page.next,
            wait: None,
        }),
        Err(error) => Ok(ServerList {
            wait: Some(servers::wait_of(&error).ok_or(error)?.as_secs()),
            servers: Vec::new(),
            next: cursor,
        }),
    }
}

fn place_of(text: &str) -> Result<u64> {
    match target::parse_place(text)? {
        Destination::Ready(Target::Place { place_id, .. }) => Ok(place_id),
        _ => Err(Error::BadPlace),
    }
}

#[tauri::command]
async fn find_player<R: Runtime>(
    app: AppHandle<R>,
    user_ids: Vec<u64>,
    place: String,
    username: String,
) -> Result<Found> {
    servers::find(&app, &user_ids, place_of(&place)?, &username).await
}

#[tauri::command]
fn stop_search(search: State<'_, Search>) {
    search.stop();
}

#[tauri::command(async)]
fn copy_server(place: String, job_id: String, link: bool) -> Result<()> {
    if !target::is_job_id(&job_id) {
        return Err(Error::BadJob);
    }
    let text = match link {
        true => format!(
            "https://www.roblox.com/games/start?placeId={}&gameInstanceId={job_id}",
            place_of(&place)?
        ),
        false => job_id,
    };
    clipboard::copy(&text, false).map_err(Error::Clipboard)
}

#[tauri::command]
fn hide_names(watch: State<'_, Watch>, hidden: bool, order: Vec<u64>) {
    watch.hide_names(hidden, order);
}

#[tauri::command]
fn stop_launches(queue: State<'_, Queue>) {
    queue.stop();
}

#[tauri::command]
async fn open_browser<R: Runtime>(app: AppHandle<R>, user_ids: Vec<u64>) -> Result<()> {
    for user_id in user_ids {
        let account = app.state::<Store>().get(user_id)?;
        browser::open(&app, account)?;
    }
    Ok(())
}

#[tauri::command]
fn status(
    locks: State<'_, Locks>,
    prefs: State<'_, Prefs>,
    api: State<'_, Api>,
    store: State<'_, Store>,
    watch: State<'_, Watch>,
    updates: State<'_, Updates>,
) -> Status {
    let settings = prefs.settings();
    let mut owners: HashMap<u64, u64> = HashMap::new();
    for (user_id, tracker_id) in store.tracker_ids() {
        owners.insert(tracker_id, user_id);
    }
    // accounts locked by an older version don't have one yet
    owners.remove(&0);
    let clients = watch.open().into_iter().map(|client| OpenClient {
        process_id: client.process_id,
        user_id: owners.get(&client.tracker_id).copied(),
        since: client
            .started
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as u64),
    });
    Status {
        multi: settings.multi,
        ready: locks.set(settings.multi),
        clients: clients.collect(),
        api_port: settings.api.then_some(settings.api_port),
        api_problem: api.problem(),
        live: watch.live(settings.rejoin, &store.readable_ids()),
        update: updates.ready(),
    }
}

#[tauri::command]
fn settings(prefs: State<'_, Prefs>) -> Result<Settings> {
    Ok(prefs.get()?.settings)
}

#[tauri::command]
async fn save_settings<R: Runtime>(app: AppHandle<R>, settings: Settings) -> Result<Settings> {
    let before = app.state::<Prefs>().get()?.settings;
    let settings = app.state::<Prefs>().save_settings(settings)?;
    if (before.api, before.api_port) != (settings.api, settings.api_port) {
        app.state::<Api>().apply(&app, &settings).await;
    }
    if before.debug != settings.debug {
        set_debug(&app, settings.debug);
    }
    Ok(settings)
}

fn set_debug<R: Runtime>(app: &AppHandle<R>, wanted: bool) {
    let folder = app.path().app_local_data_dir().ok();
    journal::debug(folder.as_deref().filter(|_| wanted));
}

#[tauri::command]
fn read_log(total: usize) -> News {
    journal::since(total)
}

#[tauri::command(async)]
fn copy_log() -> Result<()> {
    clipboard::copy(&journal::all(), false).map_err(Error::Clipboard)
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Folder {
    App,
    RobloxLogs,
}

#[tauri::command(async)]
fn open_folder<R: Runtime>(app: AppHandle<R>, folder: Folder) -> Result<()> {
    let path = match folder {
        Folder::App => app.path().app_local_data_dir()?,
        Folder::RobloxLogs => actions::roblox_folder(&app)?.join("logs"),
    };
    launch::open(&HSTRING::from(path.as_path())).map_err(Error::Folder)
}

#[tauri::command(async)]
fn join_discord() -> Result<()> {
    launch::open(h!("https://escaliba.net/discord")).map_err(Error::Browser)
}

#[tauri::command(async)]
fn open_github() -> Result<()> {
    launch::open(h!("https://github.com/escaliba/account-manager")).map_err(Error::Browser)
}

#[tauri::command(async)]
fn save_backup<R: Runtime>(window: WebviewWindow<R>, password: String) -> Result<Option<usize>> {
    backup::save(&window, &password)
}

#[tauri::command(async)]
fn pick_backup<R: Runtime>(window: WebviewWindow<R>) -> Result<Option<String>> {
    backup::pick(&window)
}

#[tauri::command]
async fn restore_backup<R: Runtime>(
    window: WebviewWindow<R>,
    password: String,
) -> Result<Restored> {
    let app = window.app_handle().clone();
    let restored = spawn_blocking(move || backup::restore(&window, &password)).await??;
    let settings = app.state::<Prefs>().settings();
    app.state::<Api>().apply(&app, &settings).await;
    set_debug(&app, settings.debug);
    app.state::<Watch>().look_soon();
    Ok(restored)
}

#[tauri::command]
fn update_state(updates: State<'_, Updates>) -> update::View {
    updates.view()
}

#[tauri::command]
async fn check_update<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    update::check(&app).await;
    Ok(())
}

#[tauri::command(async)]
fn install_update<R: Runtime>(app: AppHandle<R>) -> Result<()> {
    update::install(&app, true)
}

#[tauri::command(async)]
fn save_looks<R: Runtime>(
    window: WebviewWindow<R>,
    prefs: State<'_, Prefs>,
    looks: Looks,
) -> Result<()> {
    let looks = looks.checked()?;
    prefs.save_looks(looks.clone())?;
    dress(&window, &looks);
    Ok(())
}

fn dress<R: Runtime>(window: &WebviewWindow<R>, looks: &Looks) {
    let usual = window.app_handle().config().app.windows.first();
    let title = match looks.title.is_empty() {
        true => usual.map_or("", |it| &it.title),
        false => &looks.title,
    };
    let _ = window.set_title(title);
    if let Some(ground) = looks.ground() {
        let _ = window.set_background_color(Some(ground));
    }
    let _ = window.set_zoom(looks.scale());
    let _ = shape::at_least(window, looks.scale());
}

#[tauri::command(async)]
fn copy_theme(theme: Theme) -> Result<()> {
    clipboard::copy(&theme.write()?, false).map_err(Error::Clipboard)
}

#[tauri::command(async)]
fn paste_theme() -> Result<Theme> {
    Theme::read(&clipboard::read().unwrap_or_default())
}

fn view(games: &[Game], icons: &HashMap<u64, String>) -> Vec<GameView> {
    games
        .iter()
        .map(|game| GameView {
            text: game.text.clone(),
            place_id: game.place_id,
            name: game.title(),
            icon: game.place_id.and_then(|id| icons.get(&id).cloned()),
            players: None,
            private: game.private,
        })
        .collect()
}

fn show(saved: &Saved, icons: &HashMap<u64, String>) -> Games {
    Games {
        favorites: view(&saved.favorites, icons),
        recent: view(&saved.recent, icons),
    }
}

#[tauri::command]
fn games(prefs: State<'_, Prefs>, pictures: State<'_, Pictures>) -> Result<Games> {
    Ok(show(&prefs.get()?, &pictures.saved(Kind::Game)))
}

#[tauri::command]
async fn refresh_games<R: Runtime>(app: AppHandle<R>) -> Result<Games> {
    let named = actions::fill_games(&app).await;
    let saved = app.state::<Prefs>().get()?;
    let ids: HashSet<u64> = saved.unique().iter().filter_map(|it| it.place_id).collect();
    let ids: Vec<u64> = ids.into_iter().collect();
    let (roblox, pictures) = (app.state::<Roblox>(), app.state::<Pictures>());
    let current = roblox.icons(&ids).await?;
    let mut icons = pictures.refresh(&roblox, Kind::Game, current).await?;
    let unused: Vec<u64> = icons
        .keys()
        .copied()
        .filter(|id| !ids.contains(id))
        .collect();
    if !unused.is_empty() {
        pictures.forget(Kind::Game, &unused)?;
        icons.retain(|id, _| ids.contains(id));
    }
    named.map(|()| show(&saved, &icons))
}

#[tauri::command]
fn add_favorite(prefs: State<'_, Prefs>, text: String) -> Result<()> {
    prefs.add_favorite(&text)
}

#[tauri::command]
fn rename_favorite(prefs: State<'_, Prefs>, text: String, label: String) -> Result<Option<String>> {
    prefs.rename_favorite(&text, &label)
}

#[tauri::command]
fn remove_favorite(prefs: State<'_, Prefs>, text: String) -> Result<()> {
    prefs.remove_favorite(&text)
}

#[tauri::command]
async fn search_games(roblox: State<'_, Roblox>, query: String) -> Result<Vec<GameView>> {
    let found = roblox.search(query.trim()).await?;
    let ids: Vec<u64> = found.iter().map(|game| game.place_id).collect();
    let icons = roblox.icons(&ids).await.unwrap_or_default();
    Ok(found
        .into_iter()
        .map(|game| GameView {
            text: game.place_id.to_string(),
            place_id: Some(game.place_id),
            icon: icons.get(&game.place_id).cloned(),
            name: game.name,
            players: Some(game.players),
            private: false,
        })
        .collect())
}

#[tauri::command]
async fn place_info(
    prefs: State<'_, Prefs>,
    roblox: State<'_, Roblox>,
    text: String,
) -> Result<Option<GameView>> {
    let Ok(mut game) = Game::describe(&text) else {
        return Ok(None);
    };
    if let Some(known) = prefs.get()?.find(&game.text) {
        game = known.clone();
    }
    if let (None, Some(place_id)) = (&game.name, game.place_id) {
        let Some(universe_id) = roblox.universe_of(place_id).await? else {
            return Ok(None);
        };
        let universes = roblox.universes(&[universe_id]).await?;
        game.name = universes.get(&universe_id).map(|it| it.name.clone());
    }
    Ok(view(&[game], &HashMap::new()).pop())
}

fn with_commands<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder.invoke_handler(tauri::generate_handler![
        start,
        unlock,
        lock,
        in_use,
        lock_group,
        lock_whole_app,
        has_hello,
        use_hello,
        unlock_with_hello,
        set_layout,
        set_app_password,
        list_accounts,
        add_account,
        import_accounts,
        pick_ram,
        drop_ram,
        unlock_ram,
        refresh_avatars,
        copy_from_accounts,
        terminate,
        arrange_windows,
        minimize_windows,
        copy_api_password,
        read_clipboard,
        edit_account,
        move_accounts,
        remove_accounts,
        join,
        follow,
        stop_launches,
        open_browser,
        servers,
        find_player,
        stop_search,
        copy_server,
        hide_names,
        status,
        settings,
        save_settings,
        save_looks,
        copy_theme,
        paste_theme,
        games,
        refresh_games,
        add_favorite,
        rename_favorite,
        remove_favorite,
        search_games,
        place_info,
        read_log,
        copy_log,
        open_folder,
        join_discord,
        open_github,
        save_backup,
        pick_backup,
        restore_backup,
        update_state,
        check_update,
        install_update
    ])
}

fn settle_in(folder: PathBuf) -> std::result::Result<folder::Claim, String> {
    let claim = folder::claim(&folder).map_err(|error| {
        format!("The account manager is already open, or its folder can't be used. {error}")
    })?;
    folder::take_over(&folder)
        .map_err(|error| format!("Your accounts couldn't be moved to their new folder: {error}"))?;
    Ok(claim)
}

fn windows_build() -> u32 {
    let mut version = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let _ = unsafe { RtlGetVersion(&mut version) };
    version.dwBuildNumber
}

fn log_panics() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        journal::note(format!("Crashed: {panic}"));
        usual(panic);
    }));
}

fn complain(problem: &str) {
    let text = HSTRING::from(problem);
    unsafe { MessageBoxW(None, &text, w!("Escaliba Account Manager"), MB_ICONERROR) };
}

pub fn run() {
    let first = tauri::Builder::default().plugin(tauri_plugin_single_instance::init(
        |app, _arguments, _folder| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        },
    ));
    let first = first.plugin(tauri_plugin_updater::Builder::new().build());
    let app = with_commands(first)
        .setup(|app| {
            let handle = app.handle().clone();
            let folder = app.path().app_local_data_dir()?;
            let _ = std::fs::remove_dir_all(browser::folder(&handle)?);
            let saved = folder.join("settings.dat");
            let is_new = !saved.exists();
            let prefs = Prefs::open(saved);
            if is_new {
                let _ = prefs.save_looks(Looks::for_new(theme::windows_is_light()));
            }
            let (settings, shape) = (prefs.settings(), prefs.window());
            let looks = prefs.looks();
            journal::note(format!(
                "Escaliba Account Manager {}, Windows build {}, WebView2 {}",
                app.package_info().version,
                windows_build(),
                tauri::webview_version().unwrap_or_default()
            ));
            set_debug(&handle, settings.debug);
            log_panics();
            let locks = Locks::new();
            locks.set(settings.multi);
            app.manage(locks);
            app.manage(prefs);
            app.manage(Roblox::new()?);
            app.manage(Store::open(folder.join("accounts.dat")));
            app.manage(Pictures::open(folder.join("pictures.dat")));
            app.manage(Api::default());
            app.manage(Resizes::default());
            app.manage(SignInFiles::new(&actions::roblox_folder(&handle)?));
            app.manage(Watch::default());
            app.manage(Search::default());
            app.manage(Picked::default());
            app.manage(Waiting::default());
            app.manage(Updates::new(&handle));
            update::install_kept(&handle);
            let (queue, worker) = actions::queue(&handle);
            app.manage(queue);
            spawn(worker);
            spawn(watch::run(handle.clone()));
            spawn(update::run(handle.clone()));
            if let Some(window) = app.get_webview_window("main") {
                if let Some(shape) = shape {
                    let _ = shape::restore(&window, shape);
                }
                dress(&window, &looks);
                // the page shows the window once it's drawn, this is for when it can't
                spawn(async move {
                    sleep(Duration::from_secs(4)).await;
                    let _ = window.show();
                });
            }
            spawn(async move { handle.state::<Api>().apply(&handle, &settings).await });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::Resized(_) => shape::resized(window),
                WindowEvent::CloseRequested { .. } => shape::keep(window),
                WindowEvent::Destroyed => window.app_handle().exit(0),
                _ => (),
            }
        })
        .build(tauri::generate_context!())
        .expect("the account manager failed to start");
    // the windows open in run, and Edge would already be using the folder by then
    let _claim = match app.path().app_local_data_dir().map(settle_in) {
        Ok(Ok(claim)) => claim,
        Ok(Err(problem)) => return complain(&problem),
        Err(error) => return complain(&error.to_string()),
    };
    app.run(|app, event| {
        if matches!(event, RunEvent::Exit) {
            clipboard::clear_secret();
            update::install_on_exit(app);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    #[test]
    fn a_locked_account_only_gives_away_what_is_public() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().join("accounts.dat"));
        for id in [1, 2] {
            let user = roblox::User {
                id,
                name: format!("user{id}"),
                display_name: String::new(),
            };
            let (cookie, password) = (format!("cookie-{id}"), format!("secret-{id}"));
            store.log_in(user, cookie, Some(password)).unwrap();
        }
        store.move_to(&[2], "Mains", None).unwrap();
        let get = |ids: &[u64], what| details(&store, ids, what).unwrap();
        assert_eq!(get(&[2], Detail::Login), ["user2:secret-2"]);
        store.set_password("", Some("long enough"), false).unwrap();
        store.lock_group("Mains", true).unwrap();
        assert_eq!(get(&[1, 2], Detail::Username), ["user1", "user2"]);
        for held in [true, false] {
            store.lock(Part::Groups).unwrap();
            if !held {
                store.let_go(Part::Groups).unwrap();
            }
            assert_eq!(get(&[1, 2], Detail::Username), ["user1", "user2"]);
            assert_eq!(get(&[2], Detail::UserId), ["2"]);
            let link = "https://www.roblox.com/users/2/profile";
            assert_eq!(get(&[2], Detail::Profile), [link]);
            for what in [Detail::Cookie, Detail::Password, Detail::Login] {
                assert!(get(&[2], what).is_empty());
                assert!(!get(&[1, 2], what)[0].contains('2'));
            }
        }
        store.unlock("long enough").unwrap();
        store.lock_whole_app(true).unwrap();
        store.lock(Part::App).unwrap();
        assert!(details(&store, &[2], Detail::Username).is_err());
    }

    fn asks_for_accounts(label: &str, origin: &str) -> bool {
        let folder = tempfile::tempdir().unwrap();
        let app = with_commands(mock_builder())
            .manage(Store::open(folder.path().join("accounts.dat")))
            .build(tauri::generate_context!())
            .unwrap();
        let window = app.get_webview_window(label).unwrap_or_else(|| {
            WebviewWindowBuilder::new(&app, label, WebviewUrl::default())
                .build()
                .unwrap()
        });
        let request = InvokeRequest {
            cmd: "list_accounts".into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: origin.parse().unwrap(),
            body: InvokeBody::default(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        };
        get_ipc_response(&window, request).is_ok()
    }

    #[test]
    fn only_the_main_window_can_use_commands() {
        assert!(asks_for_accounts("main", "http://tauri.localhost"));
        assert!(!asks_for_accounts(login::WINDOW, "http://tauri.localhost"));
        assert!(!asks_for_accounts(
            login::WINDOW,
            "https://www.roblox.com/login"
        ));
        assert!(!asks_for_accounts(
            "browser-1",
            "https://www.roblox.com/home"
        ));
        assert!(!asks_for_accounts("main", "https://www.roblox.com/login"));
    }

    #[test]
    fn the_page_never_receives_a_cookie_or_password() {
        let view = AccountView::from(Account {
            user_id: 1,
            username: "name".into(),
            display_name: "Name".into(),
            cookie: "secret-value".into(),
            password: "secret-value".into(),
            tracker_id: 5,
            ..Account::default()
        });
        assert!(
            !serde_json::to_string(&view)
                .unwrap()
                .contains("secret-value")
        );
    }
}
