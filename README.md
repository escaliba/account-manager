# Escaliba Account Manager

Roblox account manager for Windows, in Rust, Tauri and React.

Get the setup from [Releases](https://github.com/escaliba/account-manager/releases). It keeps itself up to date, which you can switch off. Questions and ideas go in the [Discord](https://escaliba.net/discord).

![Accounts](screenshots/accounts.png)

<p>
  <img src="screenshots/servers.png" alt="Server list" width="49.3%">
  <img src="screenshots/themes.png" alt="Themes" width="49.3%">
</p>

Coming from Roblox Account Manager or a fork? Press Import, From RAM, and pick its `AccountData.json`.

Themes are included, and you can make your own. The default one looks like [clumsy](https://github.com/jagt/clumsy), the RAM one like [Roblox Account Manager](https://github.com/ic3w0lf22/Roblox-Account-Manager).

To build it yourself you need Bun, Rust and the Visual Studio C++ build tools. The app ends up in `src-tauri/target/release`.

```sh
bun install
bun run tauri build --no-bundle
```

Accounts and saved passwords are kept in `%LOCALAPPDATA%\AccountManager`, encrypted with your Windows account. That alone doesn't stop other programs you run from opening them, so for real encryption set an app password in Settings, Security. It can't be reset. Backup files for moving to another PC are in the same place.
