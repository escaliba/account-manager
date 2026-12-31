use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::browser;
use crate::error::Result;
use crate::inside::Part;
use crate::instance::Client;
use crate::login;
use crate::prefs::{Prefs, Settings};
use crate::queue::Queue;
use crate::store::Store;
use crate::watch::Watch;

pub fn lock<R: Runtime>(app: &AppHandle<R>, part: Part, clients: &[Client]) -> Result<()> {
    let store = app.state::<Store>();
    if !store.can_lock() {
        return Ok(());
    }
    let secret = store.ids_in(part);
    browser::close(app, &secret);
    if let Some(login) = app.get_webview_window(login::WINDOW)
        && part == Part::App
        && store.lock_view().whole_app
    {
        let _ = login.destroy();
    }
    store.lock(part)?;
    app.state::<Watch>().forget_presence(&secret);
    settle(app, clients);
    let _ = app.emit_to("main", "locked", ());
    Ok(())
}

pub fn lock_if_unused<R: Runtime>(app: &AppHandle<R>, settings: &Settings, clients: &[Client]) {
    let watch = app.state::<Watch>();
    let others = app.webview_windows().into_iter();
    let mut others = others.filter(|(label, _)| label != "main");
    if others.any(|(_, window)| window.is_focused().unwrap_or(false)) {
        watch.used();
    }
    let limit = Duration::from_secs(60 * u64::from(settings.auto_lock_after));
    if settings.auto_lock && watch.unused_for(Instant::now()) >= limit {
        let _ = lock(app, Part::App, clients);
    }
}

pub fn settle<R: Runtime>(app: &AppHandle<R>, clients: &[Client]) {
    for part in [Part::Groups, Part::App] {
        settle_part(app, part, clients);
    }
}

fn settle_part<R: Runtime>(app: &AppHandle<R>, part: Part, clients: &[Client]) {
    let store = app.state::<Store>();
    if !store.is_held(part) {
        return;
    }
    let (queue, watch) = (app.state::<Queue>(), app.state::<Watch>());
    let secret = store.ids_in(part);
    let rejoins = app.state::<Prefs>().settings().rejoin;
    let still_open = || {
        let accounts = store.in_memory();
        let mut accounts = accounts.iter().filter(|it| secret.contains(&it.user_id));
        accounts.any(|it| clients.iter().any(|open| open.tracker_id == it.tracker_id))
    };
    let launching = secret.iter().any(|user_id| queue.has(*user_id));
    if launching || rejoins && (watch.is_starting(Instant::now()) || still_open()) {
        return;
    }
    // a renewed cookie from a request still under way has to be saved before its account is dropped
    if let Some(_nobody) = watch.no_cookie_in_use() {
        let _ = store.let_go(part);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions;
    use crate::error::Error;
    use crate::roblox::User;
    use std::time::SystemTime;
    use tauri::test::{MockRuntime, mock_app};

    const PASSWORD: &str = "long enough";

    fn app(
        folder: &tempfile::TempDir,
        whole_app: bool,
        change: impl FnOnce(&mut Settings),
    ) -> AppHandle<MockRuntime> {
        let app = mock_app().handle().clone();
        let store = Store::open(folder.path().join("accounts.dat"));
        for id in [1, 2] {
            let user = User {
                id,
                name: format!("user{id}"),
                display_name: String::new(),
            };
            store.log_in(user, format!("cookie-{id}"), None).unwrap();
        }
        store.move_to(&[2], "Mains", None).unwrap();
        store.set_password("", Some(PASSWORD), whole_app).unwrap();
        if !whole_app {
            store.lock_group("Mains", true).unwrap();
        }
        let prefs = Prefs::open(folder.path().join("settings.dat"));
        let mut settings = Settings::default();
        change(&mut settings);
        prefs.save_settings(settings).unwrap();
        app.manage(store);
        app.manage(prefs);
        app.manage(Watch::default());
        app.manage(actions::queue(&app).0);
        app
    }

    fn client_of(app: &AppHandle<MockRuntime>, user_id: u64) -> Client {
        Client {
            process_id: 1,
            tracker_id: app.state::<Store>().get(user_id).unwrap().tracker_id,
            started: SystemTime::now(),
        }
    }

    #[test]
    fn a_running_account_keeps_its_login_only_while_it_may_rejoin() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, false, |settings| settings.rejoin = true);
        let store = app.state::<Store>();
        let clients = [client_of(&app, 2)];
        lock(&app, Part::App, &clients).unwrap();
        assert!(matches!(store.get(2), Err(Error::UnknownAccount)));
        assert_eq!(store.get_in_memory(2).unwrap().cookie, "cookie-2");
        settle(&app, &[]);
        assert!(matches!(store.get_in_memory(2), Err(Error::Locked)));

        store.unlock(PASSWORD).unwrap();
        let prefs = app.state::<Prefs>();
        let mut settings = prefs.settings();
        settings.rejoin = false;
        prefs.save_settings(settings).unwrap();
        lock(&app, Part::App, &clients).unwrap();
        assert!(matches!(store.get_in_memory(2), Err(Error::Locked)));
        assert!(store.get(1).is_ok());
    }

    #[tokio::test]
    async fn waits_for_a_cookie_that_is_in_use() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, true, |_| ());
        let (store, watch) = (app.state::<Store>(), app.state::<Watch>());
        let using = watch.use_cookie().await;
        lock(&app, Part::App, &[]).unwrap();
        assert!(matches!(store.all(), Err(Error::Locked)));
        store
            .edit_in_memory(1, |account| account.cookie = "renewed".into())
            .unwrap();
        settle(&app, &[]);
        assert!(store.is_held(Part::App));
        drop(using);
        settle(&app, &[]);
        assert!(!store.is_held(Part::App) && store.is_locked());
        store.unlock(PASSWORD).unwrap();
        assert_eq!(store.get(1).unwrap().cookie, "renewed");
    }

    #[test]
    fn locks_by_itself_only_when_unused_and_wanted() {
        let folder = tempfile::tempdir().unwrap();
        let app = app(&folder, false, |_| ());
        let (store, watch) = (app.state::<Store>(), app.state::<Watch>());
        let mut settings = app.state::<Prefs>().settings();
        watch.used();
        lock_if_unused(&app, &settings, &[]);
        assert!(!store.is_locked());
        settings.auto_lock_after = 0;
        settings.auto_lock = false;
        lock_if_unused(&app, &settings, &[]);
        assert!(!store.is_locked());
        settings.auto_lock = true;
        lock_if_unused(&app, &settings, &[]);
        assert!(store.is_locked());
    }
}
