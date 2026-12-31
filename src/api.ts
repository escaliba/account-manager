import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export interface Account {
  user_id: number;
  username: string;
  display_name: string;
  alias: string;
  description: string;
  group: string;
  last_used: number;
  has_password: boolean;
}

export interface Game {
  text: string;
  place_id: number | null;
  name: string;
  icon: string | null;
  players: number | null;
  private: boolean;
}

export interface Games {
  favorites: Game[];
  recent: Game[];
}

export interface Named {
  user_id: number;
  username: string;
}

export interface Lock {
  has_password: boolean;
  app_locked: boolean;
  locked: boolean;
  whole_app: boolean;
  groups: { name: string; count: number; accounts: Named[] }[];
  hello: boolean;
}

export interface Layout {
  order: string[];
  folded: string[];
}

export interface Listing {
  accounts: Account[];
  lock: Lock;
  layout: Layout;
}

export interface Start extends Listing {
  problem: string | null;
  avatars: Avatars;
  games: Games;
  looks: Looks;
  updated: string | null;
}

export interface Report {
  added: Account[];
  failed: { line: number; reason: string }[];
}

export interface Theme {
  id: string;
  name: string;
  window: string;
  list: string;
  fields: string;
  buttons: string;
  text: string;
  dim: string;
  lines: string;
  accent: string;
  radius: number;
  classic: boolean;
  boxed: boolean;
  font: string;
}

export interface Looks {
  chosen: string;
  ground: string;
  own: Theme[];
  title: string;
  size: number;
}

export interface Status {
  multi: boolean;
  ready: boolean;
  api_port: number | null;
  api_problem: string | null;
  live: Record<string, Live>;
  clients: Client[];
  update: string | null;
}

export interface Client {
  process_id: number;
  user_id: number | null;
  since: number;
}

export interface Live {
  state: "unknown" | "offline" | "online" | "playing" | "studio";
  game: string | null;
  job_id: string | null;
  here: boolean;
  note: string | null;
}

export interface Busy {
  user_id: number;
  game: string | null;
  sure: boolean;
}

export interface Server {
  job_id: string;
  playing: number;
  most: number;
  ping: number | null;
}

export interface ServerList {
  servers: Server[];
  next: string | null;
  wait: number | null;
}

export type Found =
  | { state: "here"; place_id: number; game: string | null; server: Server; sure: boolean }
  | { state: "nowhere"; looked: number }
  | { state: "hidden" }
  | { state: "stopped" };

export interface Looking {
  looked: number;
  wait: number | null;
}

export interface Settings {
  multi: boolean;
  close_old: boolean;
  rejoin: boolean;
  name_windows: boolean;
  save_passwords: boolean;
  auto_lock: boolean;
  auto_lock_after: number;
  async_launch: boolean;
  delay: number;
  limit_fps: boolean;
  fps: number;
  api: boolean;
  api_port: number;
  api_password: string;
  api_accounts: boolean;
  api_launch: boolean;
  api_edit: boolean;
  launch_arguments: string;
  debug: boolean;
  auto_update: boolean;
}

export interface Restored {
  added: number;
  known: number;
  unlocked: string[];
}

export interface Update {
  installed: boolean;
  current: string;
  state: "idle" | "checking" | "current" | "downloading" | "ready" | "failed";
  version: string | null;
  notes: string | null;
  percent: number;
  problem: string | null;
}

export interface Progress {
  user_id: number;
  state: "waiting" | "launching" | "limited" | "done" | "failed" | "stopped";
  message: string | null;
}

export type Avatars = Record<string, string>;
export type Detail = "username" | "password" | "login" | "cookie" | "user_id" | "profile";

export const start = () => invoke<Start>("start");
export const unlock = (password: string) => invoke<void>("unlock", { password });
export const lock = (onlyGroups = false) => invoke<void>("lock", { onlyGroups });
export const hasHello = () => invoke<boolean>("has_hello");
export const useHello = (wanted: boolean) => invoke<boolean>("use_hello", { wanted });
export const unlockWithHello = () => invoke<boolean>("unlock_with_hello");
export const setLayout = (layout: Layout) => invoke<void>("set_layout", { layout });
export const inUse = () => invoke<void>("in_use");
export const lockGroup = (group: string, wanted: boolean) =>
  invoke<void>("lock_group", { group, wanted });
export const lockWholeApp = (wanted: boolean) => invoke<void>("lock_whole_app", { wanted });
export const setAppPassword = (current: string, next: string, wholeApp: boolean) =>
  invoke<void>("set_app_password", { current, new: next, wholeApp });

export const listAccounts = () => invoke<Listing>("list_accounts");
export const refreshAvatars = () => invoke<Avatars>("refresh_avatars");
export const addByLogin = () => invoke<Account>("add_account");
export const importAccounts = (text: string) => invoke<Report>("import_accounts", { text });
export const editAccount = (userId: number, alias: string, description: string) =>
  invoke<void>("edit_account", { userId, alias, description });
export const moveAccounts = (userIds: number[], group: string, before: number | null) =>
  invoke<void>("move_accounts", { userIds, group, before });
export const removeAccounts = (userIds: number[]) => invoke<void>("remove_accounts", { userIds });

export const join = (
  userIds: number[],
  place: string,
  job: string,
  shuffle: boolean,
  force: boolean,
) => invoke<Busy[]>("join", { userIds, place, job, shuffle, force });
export const follow = (userIds: number[], username: string, force: boolean) =>
  invoke<Busy[]>("follow", { userIds, username, force });
export const loadServers = (place: string, fullest: boolean, cursor: string | null) =>
  invoke<ServerList>("servers", { place, fullest, cursor });
export const findPlayer = (userIds: number[], place: string, username: string) =>
  invoke<Found>("find_player", { userIds, place, username });
export const stopSearch = () => invoke<void>("stop_search");
export const copyServer = (place: string, jobId: string, link: boolean) =>
  invoke<void>("copy_server", { place, jobId, link });
export const hideNames = (hidden: boolean, order: number[]) =>
  invoke<void>("hide_names", { hidden, order });
export const terminate = (processIds: number[]) =>
  invoke<number>("terminate", { processIds });
export const arrangeWindows = () => invoke<number>("arrange_windows");
export const minimizeWindows = () => invoke<number>("minimize_windows");
export const stopLaunches = () => invoke<void>("stop_launches");
export const openBrowser = (userIds: number[]) => invoke<void>("open_browser", { userIds });

export const copyFromAccounts = (userIds: number[], what: Detail) =>
  invoke<number>("copy_from_accounts", { userIds, what });
export const copyApiPassword = () => invoke<void>("copy_api_password");
export const readClipboard = () => invoke<string | null>("read_clipboard");

export const loadStatus = () => invoke<Status>("status");
export const loadSettings = () => invoke<Settings>("settings");
export const saveSettings = (settings: Settings) => invoke<Settings>("save_settings", { settings });

export const readLog = (total: number) =>
  invoke<{ total: number; lines: string[] }>("read_log", { total });
export const copyLog = () => invoke<void>("copy_log");
export const joinDiscord = () => invoke<void>("join_discord");
export const openGithub = () => invoke<void>("open_github");
export const openFolder = (folder: "app" | "roblox_logs") =>
  invoke<void>("open_folder", { folder });

export type Brought = { state: "password" } | { state: "done"; added: number; known: number };
export const pickRam = () => invoke<Brought | null>("pick_ram");
export const dropRam = (file: number[]) => invoke<Brought>("drop_ram", { file });
export const unlockRam = (password: string) => invoke<Brought>("unlock_ram", { password });

export const saveBackup = (password: string) =>
  invoke<number | null>("save_backup", { password });
export const pickBackup = () => invoke<string | null>("pick_backup");
export const restoreBackup = (password: string) =>
  invoke<Restored>("restore_backup", { password });

export const loadUpdate = () => invoke<Update>("update_state");
export const checkUpdate = () => invoke<void>("check_update");
export const installUpdate = () => invoke<void>("install_update");

export const saveLooks = (looks: Looks) => invoke<void>("save_looks", { looks });
export const copyTheme = (theme: Theme) => invoke<void>("copy_theme", { theme });
export const pasteTheme = () => invoke<Theme>("paste_theme");

export const loadGames = () => invoke<Games>("games");
export const refreshGames = () => invoke<Games>("refresh_games");
export const addFavorite = (text: string) => invoke<void>("add_favorite", { text });
export const renameFavorite = (text: string, label: string) =>
  invoke<string | null>("rename_favorite", { text, label });
export const removeFavorite = (text: string) => invoke<void>("remove_favorite", { text });
export const searchGames = (query: string) => invoke<Game[]>("search_games", { query });
export const placeInfo = (text: string) => invoke<Game | null>("place_info", { text });

export const onLaunch = (react: (progress: Progress) => void) =>
  listen<Progress>("launch", (event) => react(event.payload));
export const onImport = (react: (step: [number, number]) => void) =>
  listen<[number, number]>("import", (event) => react(event.payload));
export const onSearch = (react: (looking: Looking) => void) =>
  listen<Looking>("search", (event) => react(event.payload));
export const onAccountsChanged = (react: () => void) => listen("accounts", react);
export const onLocked = (react: () => void) => listen("locked", react);
