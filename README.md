# Account Manager

Roblox account manager for Windows, in Rust, Tauri and React.

Get the setup from [Releases](https://github.com/escaliba/account-manager/releases). It keeps itself up to date, which you can switch off. Questions and ideas go in the [Discord](https://discord.gg/fnpNyCsG4u).

Coming from Roblox Account Manager or a fork? Press Import, From RAM, and pick its `AccountData.json`.

Themes are included, and you can make your own. The default one looks like [clumsy](https://github.com/jagt/clumsy), the RAM one like [Roblox Account Manager](https://github.com/ic3w0lf22/Roblox-Account-Manager).

To build it yourself you need Bun, Rust and the Visual Studio C++ build tools. The app ends up in `src-tauri/target/release`.

```sh
bun install
bun run tauri build --no-bundle
```

Accounts and saved passwords are kept in `%LOCALAPPDATA%\AccountManager`, encrypted with your Windows account and, if you set one, an app password. That password can't be reset. To move to another PC, save a backup file in Settings, Security.
