const COMMANDS: &[&str] = &[
    "start",
    "unlock",
    "lock",
    "in_use",
    "lock_group",
    "lock_whole_app",
    "set_app_password",
    "list_accounts",
    "add_account",
    "import_accounts",
    "refresh_avatars",
    "edit_account",
    "move_accounts",
    "remove_accounts",
    "join",
    "follow",
    "stop_launches",
    "open_browser",
    "servers",
    "hide_names",
    "copy_from_accounts",
    "copy_api_password",
    "read_clipboard",
    "status",
    "settings",
    "save_settings",
    "games",
    "refresh_games",
    "add_favorite",
    "rename_favorite",
    "remove_favorite",
    "search_games",
    "place_info",
];

fn main() {
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("tauri build script failed");
}
