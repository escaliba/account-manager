import {
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  useEffect,
  useState,
} from "react";
import {
  type Lock,
  type Looks,
  type Restored,
  type Settings,
  copyApiPassword,
  hasHello,
  loadSettings,
  lockWholeApp,
  openFolder,
  pickBackup,
  saveSettings,
  useHello as wantHello,
} from "./api";
import { BackupForm } from "./BackupForm";
import { Icon } from "./Icon";
import { LogView } from "./LogView";
import { PasswordForm } from "./PasswordForm";
import { ReleasesTab } from "./ReleasesTab";
import { ThemesTab } from "./ThemesTab";
import { useStored } from "./useStored";

type Toggle = {
  [Key in keyof Settings]: Settings[Key] extends boolean ? Key : never;
}[keyof Settings];
const TABS = {
  launching: "Launching",
  security: "Security",
  accounts: "Accounts",
  themes: "Themes",
  developer: "Developer",
  releases: "Releases",
};
export type Tab = keyof typeof TABS;
const ICONS = {
  launching: "play",
  security: "shield",
  accounts: "person",
  themes: "drop",
  developer: "code",
  releases: "download",
} as const;
const NAMES = Object.keys(TABS) as Tab[];

type Amount = "delay" | "fps" | "api_port" | "auto_lock_after";

interface Props {
  problem: string | null;
  lock: Lock;
  looks: Looks;
  onLooks: (looks: Looks, typing?: boolean) => void;
  opens: Tab | null;
  setsPassword: boolean;
  playing: boolean;
  forGroup: string | null;
  hidden: boolean;
  statusHidden: boolean;
  onHideStatus: (hidden: boolean) => void;
  covered: boolean;
  onUnlock: (then: () => Promise<void>) => void;
  onError: (error: unknown) => void;
  onSaved: () => void;
  onLockChanged: () => Promise<void>;
  onPassword: () => Promise<void>;
  onRestored: () => Promise<void>;
  onClose: () => void;
}

const count = (accounts: number) => (accounts === 1 ? "1 account" : `${accounts} accounts`);

export function SettingsView(props: Props) {
  const { problem, lock, setsPassword, forGroup, hidden, onError, onSaved, onClose } = props;
  const { covered, looks, onLooks, onUnlock, onLockChanged, onPassword } = props;
  const { opens, playing, statusHidden, onHideStatus, onRestored } = props;
  const [lastTab, setLastTab] = useStored("settings-tab");
  const [tab, setTab] = useState<Tab>(
    opens ?? NAMES.find((it) => it === lastTab) ?? "launching",
  );
  const [settings, setSettings] = useState<Settings | null>(null);
  const [copied, setCopied] = useState(false);
  const [form, setForm] = useState<"set" | "change" | "remove" | null>(setsPassword ? "set" : null);
  const [hasPin, setHasPin] = useState(lock.hello);
  const [busy, setBusy] = useState(false);
  const [backup, setBackup] = useState<{ file: string | null } | null>(null);
  const [outcome, setOutcome] = useState<string | null>(null);
  const [reading, setReading] = useState(false);

  useEffect(() => {
    loadSettings().then(setSettings, onError);
  }, [onError]);

  useEffect(() => {
    hasHello().then((available) => setHasPin((now) => now || available), () => undefined);
  }, []);

  useEffect(() => {
    const close = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    addEventListener("keydown", close);
    return () => removeEventListener("keydown", close);
  }, [onClose]);

  if (!settings) return <main />;

  const change = async (part: Partial<Settings>) => {
    const before = settings;
    setSettings({ ...before, ...part });
    try {
      setSettings(await saveSettings({ ...before, ...part }));
      onSaved();
    } catch (error) {
      setSettings(before);
      onError(error);
    }
  };

  const toggle = (key: Toggle, label: ReactNode, disabled = false, amount?: ReactNode) => (
    <div className={disabled ? "row off" : "row"}>
      <label htmlFor={key}>{label}</label>
      {amount}
      <input
        id={key}
        type="checkbox"
        role="switch"
        checked={settings[key]}
        disabled={disabled}
        onChange={(event) => void change({ [key]: event.target.checked })}
      />
    </div>
  );
  const number = (key: Amount, label: string, disabled = false) => (
    <input
      key={`${key}-${settings[key]}`}
      id={key}
      className="number"
      defaultValue={settings[key]}
      aria-label={label}
      inputMode="numeric"
      maxLength={5}
      spellCheck={false}
      disabled={disabled}
      onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
      onBlur={(event) => {
        const text = event.target.value.trim();
        if (text === String(settings[key])) return;
        if (/^\d{1,5}$/.test(text) && Number(text) <= 65535) void change({ [key]: Number(text) });
        else event.target.value = String(settings[key]);
      }}
    />
  );

  const apply = async (action: "start" | "pin") => {
    setBusy(true);
    try {
      if (action === "start") await lockWholeApp(!lock.whole_app);
      else await wantHello(!lock.hello);
    } catch (error) {
      onError(error);
    }
    setBusy(false);
    await onLockChanged();
  };

  const saved = async () => {
    const renewsPin = form === "change" && lock.hello;
    setForm(null);
    // the PIN opened the old password's key
    if (renewsPin) await wantHello(true).catch(onError);
    await onPassword();
  };

  const copy = async () => {
    try {
      await copyApiPassword();
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      onError(error);
    }
  };

  const unlockedFirst = (work: () => Promise<void>) => () => {
    if (lock.locked) onUnlock(work);
    else void work();
  };
  const startSaving = unlockedFirst(async () => {
    setOutcome(null);
    setBackup({ file: null });
  });
  const startRestoring = unlockedFirst(async () => {
    setOutcome(null);
    try {
      const file = await pickBackup();
      if (file !== null) setBackup({ file });
    } catch (error) {
      onError(error);
    }
  });
  const restored = async ({ added, known, unlocked }: Restored) => {
    setBackup(null);
    const kept = known > 0 ? `, ${known} you already had` : "";
    const [first] = unlocked;
    const opened = unlocked.length > 1 ? `${unlocked.length} groups aren't` : `${first} isn't`;
    const locks = unlocked.length > 0 ? `. ${opened} locked on this PC yet` : "";
    setOutcome(`Added ${count(added)}${kept}${locks}`);
    await onRestored();
    setSettings(await loadSettings());
  };
  const lockSwitch = (id: string, label: string, action: "start" | "pin", on: boolean) => (
    <div className={lock.has_password ? "row" : "row off"}>
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        type="checkbox"
        role="switch"
        checked={on}
        disabled={!lock.has_password || busy}
        onChange={unlockedFirst(() => apply(action))}
      />
    </div>
  );

  const open = (next: Tab) => {
    setTab(next);
    setLastTab(next);
    setForm(null);
    setBackup(null);
    setOutcome(null);
    setReading(false);
  };
  const step = (event: ReactKeyboardEvent) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (!by) return;
    event.preventDefault();
    const next = NAMES[(NAMES.indexOf(tab) + by + NAMES.length) % NAMES.length];
    open(next);
    document.getElementById(`tab-${next}`)?.focus();
  };

  return (
    <main className="settings" inert={covered}>
      <div className="tabs">
        <div role="tablist" aria-orientation="vertical" onKeyDown={step}>
          {NAMES.map((name) => (
            <button
              key={name}
              id={`tab-${name}`}
              type="button"
              role="tab"
              aria-selected={name === tab}
              aria-controls="panel"
              tabIndex={name === tab ? 0 : -1}
              onClick={() => open(name)}
            >
              <Icon name={ICONS[name]} />
              {TABS[name]}
            </button>
          ))}
        </div>
        <button type="button" onClick={onClose}>
          Back
        </button>
      </div>
      <section id="panel" className="panel" role="tabpanel" aria-labelledby={`tab-${tab}`}>
        <h2>{TABS[tab]}</h2>
        {tab === "launching" && (
          <>
            {toggle("multi", "Multi accounts")}
            {toggle("close_old", "Prevent duplicate instances")}
            {toggle("rejoin", "Auto rejoin after a disconnect")}
            {toggle(
              "async_launch",
              <>
                Async launching
                {!settings.async_launch && <i>seconds apart</i>}
              </>,
              false,
              !settings.async_launch && number("delay", "Seconds between accounts"),
            )}
            {toggle("limit_fps", "FPS cap", false, number("fps", "FPS", !settings.limit_fps))}
            <div className="row">
              <label htmlFor="show_status">Status at the bottom</label>
              <input
                id="show_status"
                type="checkbox"
                role="switch"
                checked={!statusHidden}
                onChange={(event) => onHideStatus(!event.target.checked)}
              />
            </div>
          </>
        )}
        {tab === "developer" && reading && (
          <LogView onError={onError} onClose={() => setReading(false)} />
        )}
        {tab === "developer" && !reading && (
          <>
            {toggle(
              "api",
              <>
                Web server<i>port</i>
              </>,
              false,
              number("api_port", "Port"),
            )}
            <div className="row wide">
              <label htmlFor="api_password">Password</label>
              <span className="starred">
                <input
                  key={settings.api_password}
                  id="api_password"
                  className={hidden ? "masked" : undefined}
                  defaultValue={settings.api_password}
                  spellCheck={false}
                  onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
                  onBlur={(event) => {
                    const text = event.target.value.trim();
                    if (text !== settings.api_password) void change({ api_password: text });
                  }}
                />
                <button
                  type="button"
                  className="bare"
                  aria-label="Copy password"
                  title="Copy"
                  onClick={() => void copy()}
                >
                  <Icon name={copied ? "check" : "copy"} />
                </button>
              </span>
            </div>
            {toggle("api_accounts", "Can list accounts", !settings.api)}
            {toggle("api_launch", "Can launch accounts", !settings.api)}
            {toggle("api_edit", "Can edit descriptions", !settings.api)}
            <div className="row wide">
              <label htmlFor="launch_arguments">Launch arguments</label>
              <input
                key={settings.launch_arguments}
                id="launch_arguments"
                className="long"
                defaultValue={settings.launch_arguments}
                placeholder="key:value key=value"
                title="key:value goes into the launch link, key=value into the server request"
                maxLength={500}
                spellCheck={false}
                onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
                onBlur={(event) => {
                  const text = event.target.value.trim();
                  if (text !== settings.launch_arguments) void change({ launch_arguments: text });
                }}
              />
            </div>
            {toggle(
              "debug",
              <span className="about">
                Debug mode<i>logs every request to a file</i>
              </span>,
            )}
            <div className="row wide">
              <span>Log</span>
              <span className="tools">
                <button type="button" onClick={() => void openFolder("roblox_logs").catch(onError)}>
                  Roblox logs
                </button>
                <button type="button" onClick={() => void openFolder("app").catch(onError)}>
                  App folder
                </button>
                <button type="button" onClick={() => setReading(true)}>
                  Open
                </button>
              </span>
            </div>
            {problem && <p className="failed">{problem}</p>}
          </>
        )}
        {tab === "security" && (
          <>
            {backup ? (
              <BackupForm
                key={backup.file}
                file={backup.file}
                onSaved={(saved) => {
                  setBackup(null);
                  setOutcome(`Saved ${count(saved)}`);
                }}
                onRestored={restored}
                onCancel={() => setBackup(null)}
              />
            ) : form ? (
              <PasswordForm
                key={form}
                mode={form}
                forGroup={forGroup}
                onDone={saved}
                onCancel={() => setForm(null)}
              />
            ) : (
              <>
                <div className="row wide">
                  <span>App password</span>
                  <span className="tools">
                    {lock.has_password && (
                      <button type="button" onClick={() => setForm("remove")}>
                        Remove
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => setForm(lock.has_password ? "change" : "set")}
                    >
                      {lock.has_password ? "Change" : "Set"}
                    </button>
                  </span>
                </div>
                {hasPin && lockSwitch("hello", "Unlock with Windows PIN", "pin", lock.hello)}
                {lockSwitch("whole_app", "Ask for it on start", "start", lock.whole_app)}
                {toggle(
                  "auto_lock",
                  <>
                    Lock when unused<i>minutes</i>
                  </>,
                  !lock.has_password,
                  number(
                    "auto_lock_after",
                    "Minutes until it locks",
                    !lock.has_password || !settings.auto_lock,
                  ),
                )}
                <div className="row wide">
                  <span className="about">
                    Backup file<i>opens on any PC</i>
                  </span>
                  <span className="tools">
                    <button type="button" onClick={startRestoring}>
                      Restore
                    </button>
                    <button type="button" onClick={startSaving}>
                      Save
                    </button>
                  </span>
                </div>
                {outcome && (
                  <p role="status" className="hint">
                    {outcome}
                  </p>
                )}
                {!outcome && lock.has_password && lock.groups.length === 0 && (
                  <p className="hint">
                    Right-click a group to lock {lock.whole_app ? "it separately" : "only that one"}.
                  </p>
                )}
              </>
            )}
          </>
        )}
        {tab === "accounts" && (
          <>
            {toggle("name_windows", "Name windows after accounts")}
            {toggle("save_passwords", "Save Roblox passwords on log in")}
          </>
        )}
        {tab === "themes" && <ThemesTab looks={looks} onLooks={onLooks} />}
        {tab === "releases" && (
          <ReleasesTab
            automatic={toggle("auto_update", "Automatic updates")}
            installsItself={settings.auto_update}
            playing={playing}
            onError={onError}
          />
        )}
      </section>
    </main>
  );
}
