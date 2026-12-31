import { type FormEvent, type ReactNode, useEffect, useState } from "react";
import {
  type Lock,
  type Settings,
  copyApiPassword,
  loadSettings,
  lockWholeApp,
  saveSettings,
  setAppPassword,
} from "./api";
import { Icon } from "./Icon";
import { Unlock } from "./Unlock";

type Toggle = {
  [Key in keyof Settings]: Settings[Key] extends boolean ? Key : never;
}[keyof Settings];
type Amount = "delay" | "fps" | "api_port" | "auto_lock_after";

interface Props {
  problem: string | null;
  lock: Lock;
  setsPassword: boolean;
  forGroup: string | null;
  hidden: boolean;
  onError: (error: unknown) => void;
  onSaved: () => void;
  onLockChanged: () => Promise<void>;
  onPassword: () => Promise<void>;
  onClose: () => void;
}

export function SettingsView(props: Props) {
  const { problem, lock, setsPassword, forGroup, hidden, onError, onSaved, onClose } = props;
  const { onLockChanged, onPassword } = props;
  const [settings, setSettings] = useState<Settings | null>(null);
  const [copied, setCopied] = useState(false);
  const [changing, setChanging] = useState(setsPassword);
  const [asking, setAsking] = useState(false);

  useEffect(() => {
    loadSettings().then(setSettings, onError);
  }, [onError]);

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

  const askOnStart = async (wanted: boolean) => {
    try {
      await lockWholeApp(wanted);
      setAsking(false);
    } catch (error) {
      onError(error);
    }
    await onLockChanged();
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

  return (
    <main className="settings">
      <section>
        <h2>Launching</h2>
        {toggle("multi", "Multi accounts")}
        {toggle("close_old", "Prevent duplicate instances")}
        {toggle("rejoin", "Auto rejoin after a disconnect")}
        {toggle("name_windows", "Name windows after accounts")}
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
      </section>
      <div>
        <section>
          <h2>Local API</h2>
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
          {problem && <p className="failed">{problem}</p>}
        </section>
        <section>
          <h2>Security</h2>
          {toggle("save_passwords", "Save passwords on log in")}
          <div className="row wide">
            <span>App password</span>
            <button type="button" aria-expanded={changing} onClick={() => setChanging(!changing)}>
              {changing ? "Cancel" : lock.has_password ? "Change" : "Set"}
            </button>
          </div>
          {changing && (
            <PasswordForm
              hasPassword={lock.has_password}
              forGroup={forGroup}
              onError={onError}
              onDone={async () => {
                setChanging(false);
                await onPassword();
              }}
            />
          )}
          <div className={lock.has_password ? "row" : "row off"}>
            <label htmlFor="whole_app">Ask for it on start</label>
            <input
              id="whole_app"
              type="checkbox"
              role="switch"
              checked={lock.whole_app}
              disabled={!lock.has_password}
              onChange={(event) => {
                if (lock.locked) setAsking(!asking);
                else void askOnStart(event.target.checked);
              }}
            />
          </div>
          {asking && (
            <Unlock
              className="unlock"
              onUnlocked={() => askOnStart(!lock.whole_app)}
              onCancel={() => setAsking(false)}
            />
          )}
          {toggle(
            "auto_lock",
            <>
              Lock when unused<i>minutes</i>
            </>,
            !lock.has_password,
            number("auto_lock_after", "Minutes until it locks", !lock.has_password || !settings.auto_lock),
          )}
          {lock.has_password && !lock.whole_app && lock.groups.length === 0 && (
            <p className="hint">Right-click a group to lock only that one.</p>
          )}
        </section>
      </div>
      <button type="button" className="back" onClick={onClose}>
        Back
      </button>
    </main>
  );
}

interface PasswordProps {
  hasPassword: boolean;
  forGroup: string | null;
  onError: (error: unknown) => void;
  onDone: () => Promise<void>;
}

function PasswordForm({ hasPassword, forGroup, onError, onDone }: PasswordProps) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);

  const removing = hasPassword && !next && !again;
  const ready = next === again && (removing ? current !== "" : next !== "");

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    try {
      await setAppPassword(current, next, forGroup === null);
      await onDone();
    } catch (error) {
      onError(error);
    } finally {
      setBusy(false);
    }
  };

  const field = (label: string, value: string, set: (text: string) => void, focus = false) => (
    <input
      type="password"
      value={value}
      placeholder={label}
      aria-label={label}
      autoComplete="off"
      autoFocus={focus}
      onChange={(event) => set(event.target.value)}
    />
  );

  return (
    <form className="password" onSubmit={(event) => void submit(event)}>
      {hasPassword && field("Current password", current, setCurrent, true)}
      <div className="pair">
        {field("New password", next, setNext, !hasPassword)}
        {field("Again", again, setAgain)}
        <button type="submit" disabled={!ready || busy}>
          {removing ? "Remove" : "Save"}
        </button>
      </div>
      <p>
        {forGroup !== null && `Locks ${forGroup}. `}
        If you forget it, locked accounts can't be recovered.
      </p>
    </form>
  );
}
