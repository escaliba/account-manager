# Account Manager

Roblox account manager for Windows, in Rust, Tauri and React.

```sh
bun install
bun run tauri build --no-bundle
```

Needs Bun, Rust and the Visual Studio C++ build tools. The app ends up in `src-tauri/target/release`.

Accounts are kept in `%LOCALAPPDATA%\local.accountmanager.desktop`, encrypted with your Windows account and, if you set one, an app password. That password can't be reset.
