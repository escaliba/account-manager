# Account Manager

A personal Roblox account manager for Windows, built with Tauri 2, Rust and React.

- Several accounts at once, launched in the background, with rate limits waited out
- Join by place, job ID, private server link or username, pick from the server list or get a random server per account
- Shows which accounts are online or in a game, and asks before joining with one that's in a game on another PC
- Optional auto rejoin after a lost connection, never after a kick or when the account was opened elsewhere
- Windows named after their account, and shared sign-in files held so teleports don't fail with error 773
- Groups, descriptions, favorite games and a browser window per account
- Bulk import of cookies and `user:pass` lines
- Local API on port 7963 with the same method names as Roblox Account Manager

## Build

Needs Bun, Rust and the Visual Studio C++ build tools.

```sh
bun install
bun run tauri build --no-bundle
```

The app ends up in `src-tauri/target/release/account-manager.exe`.

## Test

```sh
cd src-tauri
cargo test
cargo test -- --ignored
```

The second one talks to Roblox, without an account.

## Where accounts are kept

`%LOCALAPPDATA%\local.accountmanager.desktop`

- `accounts.dat` is encrypted with the Windows account (DPAPI). With an app password set, it's also encrypted with XChaCha20-Poly1305, using a key made from the password with Argon2id.
- Every save is written next to the old file, read back and then swapped in. The last version stays in `accounts.bak`, and one per day for a week in `backups`.
- A file that can't be read is replaced by the newest good copy and kept as `accounts.broken`.
- A forgotten app password can't be reset.
