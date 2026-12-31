import { getCurrentWindow } from "@tauri-apps/api/window";
import { Icon, type IconName } from "./Icon";
import logo from "./logo-small.png";

interface Props {
  title: string;
  locked: boolean;
  groupsLocked: boolean;
  hidden: boolean;
  settingsOpen: boolean;
  onDiscord: () => void;
  onLock: () => void;
  onHide: () => void;
  onSettings: () => void;
}

export function TitleBar(props: Props) {
  const { title, locked, groupsLocked, hidden, settingsOpen } = props;
  const { onDiscord, onLock, onHide, onSettings } = props;
  const appWindow = getCurrentWindow();
  const key = (
    label: string,
    icon: IconName,
    act: () => void,
    pressed?: boolean,
  ) => (
    <button type="button" aria-label={label} title={label} aria-pressed={pressed} onClick={act}>
      <Icon name={icon} />
    </button>
  );
  return (
    <div className="bar" data-tauri-drag-region>
      <img src={logo} alt="" draggable={false} data-tauri-drag-region />
      <span data-tauri-drag-region>{title}</span>
      {!locked && (
        <>
          {key(
            hidden ? "Show usernames" : "Hide usernames",
            hidden ? "hidden" : "eye",
            onHide,
            hidden,
          )}
          {key(
            groupsLocked ? "Unlock" : "Lock",
            groupsLocked ? "lock" : "unlocked",
            onLock,
            groupsLocked,
          )}
          {key("Settings", "gear", onSettings, settingsOpen)}
          {key("Join the Discord", "discord", onDiscord)}
        </>
      )}
      {key("Minimize", "minimize", () => void appWindow.minimize())}
      {key("Close", "close", () => void appWindow.close())}
    </div>
  );
}
