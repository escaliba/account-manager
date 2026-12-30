import { getCurrentWindow } from "@tauri-apps/api/window";
import { Icon } from "./Icon";

interface Props {
  title: string;
  locked: boolean;
  canLock: boolean;
  hidden: boolean;
  settingsOpen: boolean;
  onLock: () => void;
  onHide: () => void;
  onSettings: () => void;
}

export function TitleBar(props: Props) {
  const { title, locked, canLock, hidden, settingsOpen, onLock, onHide, onSettings } = props;
  const appWindow = getCurrentWindow();
  const key = (
    label: string,
    icon: Parameters<typeof Icon>[0]["name"],
    act: () => void,
    pressed?: boolean,
  ) => (
    <button type="button" aria-label={label} title={label} aria-pressed={pressed} onClick={act}>
      <Icon name={icon} />
    </button>
  );
  return (
    <div className="bar" data-tauri-drag-region>
      <span data-tauri-drag-region>{title}</span>
      {!locked && (
        <>
          {key(
            hidden ? "Show usernames" : "Hide usernames",
            hidden ? "hidden" : "eye",
            onHide,
            hidden,
          )}
          {canLock && key("Lock", "lock", onLock)}
          {key("Settings", "gear", onSettings, settingsOpen)}
        </>
      )}
      {key("Minimize", "minimize", () => void appWindow.minimize())}
      {key("Close", "close", () => void appWindow.close())}
    </div>
  );
}
