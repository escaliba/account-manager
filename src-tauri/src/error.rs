use std::time::Duration;

use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Signed out, log in again")]
    SignedOut,
    #[error("That cookie doesn't work")]
    BadCookie,
    #[error("Rate limited by Roblox, try again in a minute")]
    RateLimited(Option<Duration>),
    #[error("Roblox error {status} {action}")]
    Roblox { status: u16, action: &'static str },
    #[error("Roblox gave no login ticket")]
    NoTicket,
    #[error("Can't reach Roblox")]
    Network(#[from] reqwest::Error),
    #[error("Roblox isn't installed")]
    RobloxMissing,
    #[error("Roblox didn't start: {0}")]
    Launch(windows::core::Error),
    #[error("Couldn't close Roblox")]
    NotClosed,
    #[error("No Roblox window found")]
    NoWindows,
    #[error("Not a place ID or game link")]
    BadPlace,
    #[error("Not a job ID")]
    BadJob,
    #[error("That server link doesn't work")]
    BadLink,
    #[error("No user called {0}")]
    UnknownUser(String),
    #[error("{0} isn't in a game")]
    NotInGame(String),
    #[error("Roblox has no picture of them to compare")]
    NoFace,
    #[error("Finding a player needs an account that's logged in")]
    NeedsLogin,
    #[error("Roblox didn't say where they are")]
    NoPresence,
    #[error("The app or a group is locked, unlock it first")]
    Locked,
    #[error("{0} is locked, unlock it first")]
    GroupLocked(String),
    #[error("Wrong password")]
    WrongPassword,
    #[error("Windows doesn't know this PIN key anymore, use your password")]
    HelloChanged,
    #[error("Cancelled")]
    HelloCancelled,
    #[error("Windows locked the PIN for now, use your password")]
    HelloLocked,
    #[error("The Windows PIN didn't work, use your password")]
    HelloFailed,
    #[error("Windows PIN: {0}")]
    Hello(windows::core::Error),
    #[error("No password saved for this one")]
    NoPassword,
    #[error("Not a cookie or user:pass")]
    BadLine,
    #[error("Can't use the clipboard: {0}")]
    Clipboard(windows::core::Error),
    #[error("Account not found")]
    UnknownAccount,
    #[error("Login cancelled")]
    LoginCancelled,
    #[error("Login is already open")]
    LoginOpen,
    #[error("{0}")]
    BadSetting(&'static str),
    #[error("No theme on the clipboard")]
    NoTheme,
    #[error("That theme has a value that can't be used")]
    BadTheme,
    #[error("Can't read saved data: {0}")]
    StoreUnreadable(String),
    #[error("Can't save: {0}")]
    StoreWrite(String),
    #[error("That's not a backup file")]
    NotBackup,
    #[error("Can't read that file: {0}")]
    BackupUnreadable(String),
    #[error("There are no accounts in that file")]
    NoAccountsInFile,
    #[error("That file only opens on the PC it was made on")]
    OtherPc,
    #[error("{0} should look like key:value or key=value")]
    BadArgument(String),
    #[error("{0} is set by the app itself")]
    TakenArgument(String),
    #[error("{0}")]
    Update(String),
    #[error("Can't open that folder: {0}")]
    Folder(windows::core::Error),
    #[error("Couldn't open your browser: {0}")]
    Browser(windows::core::Error),
    #[error("Window error: {0}")]
    Window(#[from] tauri::Error),
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
