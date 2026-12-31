import { type KeyboardEvent, type ReactNode, useEffect, useLayoutEffect, useRef } from "react";
import { type Account, type Detail, readClipboard } from "./api";
import { useSure } from "./useSure";

const EDGE = 6;

const DETAILS: [Detail, string][] = [
  ["username", "Username"],
  ["password", "Password"],
  ["login", "User:pass"],
  ["cookie", "Cookie"],
  ["user_id", "User ID"],
  ["profile", "Profile link"],
];

export interface Point {
  x: number;
  y: number;
}

interface MenuProps {
  at: Point;
  label: string;
  takesFocus: boolean;
  onClose: () => void;
  children: ReactNode;
}

function Menu({ at, label, takesFocus, onClose, children }: MenuProps) {
  const box = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const menu = box.current;
    if (!menu) return;
    const { offsetWidth, offsetHeight } = menu;
    menu.style.left = `${Math.max(EDGE, Math.min(at.x, innerWidth - offsetWidth - EDGE))}px`;
    menu.style.top = `${Math.max(EDGE, Math.min(at.y, innerHeight - offsetHeight - EDGE))}px`;
    if (!takesFocus) return;
    const before = document.activeElement as HTMLElement | null;
    menu.focus();
    return () => before?.focus();
  }, [at, takesFocus]);

  useEffect(() => {
    const outside = (event: Event) => {
      if (!box.current?.contains(event.target as Node)) onClose();
    };
    const escape = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      onClose();
    };
    addEventListener("pointerdown", outside, true);
    addEventListener("wheel", outside, true);
    addEventListener("keydown", escape, true);
    addEventListener("blur", onClose);
    addEventListener("resize", onClose);
    return () => {
      removeEventListener("pointerdown", outside, true);
      removeEventListener("wheel", outside, true);
      removeEventListener("keydown", escape, true);
      removeEventListener("blur", onClose);
      removeEventListener("resize", onClose);
    };
  }, [onClose]);

  const step = (event: KeyboardEvent) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const items = [...(box.current?.querySelectorAll<HTMLElement>("button:enabled") ?? [])];
    const from = items.indexOf(document.activeElement as HTMLElement);
    const by = event.key === "ArrowDown" ? 1 : from < 0 ? 0 : -1;
    items[(from + by + items.length) % items.length]?.focus();
  };

  return (
    <div
      ref={box}
      className="menu"
      role="menu"
      aria-label={label}
      tabIndex={-1}
      onKeyDown={step}
      onMouseDown={(event) => event.preventDefault()}
    >
      {children}
    </div>
  );
}

interface AccountMenuProps {
  at: Point;
  accounts: Account[];
  onJoin: () => void;
  onBrowser: () => void;
  onCopy: (what: Detail, label: string) => void;
  onRemove: () => void;
  onClose: () => void;
}

export function AccountMenu(props: AccountMenuProps) {
  const { at, accounts, onJoin, onBrowser, onCopy, onRemove, onClose } = props;
  const { sure, ask, confirm } = useSure();
  const several = accounts.length > 1 ? ` ${accounts.length}` : "";
  const known = accounts.some((account) => account.has_password);

  const item = (label: string, act: () => void, disabled = false) => (
    <button
      key={label}
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={() => {
        act();
        onClose();
      }}
    >
      {label}
    </button>
  );

  return (
    <Menu at={at} label="Account" takesFocus onClose={onClose}>
      {item(`Join${several && ` with${several}`}`, onJoin)}
      {item("Browser", onBrowser)}
      <h3>Copy</h3>
      <div className="copies">
        {DETAILS.map(([what, label]) =>
          item(label, () => onCopy(what, label), !known && (what === "password" || what === "login")),
        )}
      </div>
      <button
        type="button"
        role="menuitem"
        className={sure ? "final" : undefined}
        onClick={() => {
          if (!sure) return ask();
          confirm(() => {
            onRemove();
            onClose();
          });
        }}
      >
        {sure ? `Really remove${several}` : `Remove${several}`}
      </button>
    </Menu>
  );
}

interface GroupMenuProps {
  at: Point;
  lock: "none" | "open" | "shut";
  onLock: () => void;
  onUnlock: () => void;
  onRelease: () => void;
  onClose: () => void;
}

export function GroupMenu({ at, lock, onLock, onUnlock, onRelease, onClose }: GroupMenuProps) {
  const item = (label: string, act: () => void) => (
    <button
      type="button"
      role="menuitem"
      onClick={() => {
        act();
        onClose();
      }}
    >
      {label}
    </button>
  );

  return (
    <Menu at={at} label="Group" takesFocus onClose={onClose}>
      {lock === "shut" ? item("Unlock", onUnlock) : item("Lock group", onLock)}
      {lock === "open" && item("Remove lock", onRelease)}
    </Menu>
  );
}

export type TextField = HTMLInputElement | HTMLTextAreaElement;

interface TextMenuProps {
  at: Point;
  field: TextField;
  onClose: () => void;
}

export function TextMenu({ at, field, onClose }: TextMenuProps) {
  const marked = field.selectionStart !== field.selectionEnd && field.type !== "password";

  const item = (label: string, act: () => void, disabled = false) => (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={() => {
        field.focus();
        act();
        onClose();
      }}
    >
      {label}
    </button>
  );

  const paste = async () => {
    const text = await readClipboard();
    // execCommand keeps undo working and tells React about the change
    if (text) document.execCommand("insertText", false, text);
  };

  return (
    <Menu at={at} label="Text" takesFocus={false} onClose={onClose}>
      {item("Cut", () => document.execCommand("cut"), !marked)}
      {item("Copy", () => document.execCommand("copy"), !marked)}
      {item("Paste", () => void paste())}
      {item("Select all", () => field.select(), !field.value)}
    </Menu>
  );
}
