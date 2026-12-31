import {
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { type Account, type Detail, readClipboard } from "./api";
import { Icon } from "./Icon";
import { useSure } from "./useSure";

const EDGE = 6;

const PLAIN: [Detail, string][] = [
  ["username", "Username"],
  ["user_id", "User ID"],
  ["profile", "Profile link"],
];
const SECRET: [Detail, string][] = [
  ["cookie", "Cookie"],
  ["password", "Password"],
  ["login", "User:pass"],
];
const OPEN_AFTER = 80;
const CLOSE_AFTER = 220;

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

export const lower = (label: string) => label.charAt(0).toLowerCase() + label.slice(1);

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
    const own = document.activeElement?.closest("[role=menu]") ?? box.current;
    const items = [...(own?.querySelectorAll<HTMLElement>("button:enabled") ?? [])].filter(
      (it) => it.closest("[role=menu]") === own,
    );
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

function Branch({ label, children }: { label: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const timer = useRef(0);
  const byKey = useRef(false);

  const turn = (next: boolean, after: number) => {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOpen(next), after);
  };
  useEffect(() => () => clearTimeout(timer.current), []);

  useLayoutEffect(() => {
    const menu = box.current;
    if (!open || !menu) return;
    const { right, bottom } = menu.getBoundingClientRect();
    if (right > innerWidth - EDGE) menu.classList.add("flipped");
    const over = bottom - (innerHeight - EDGE);
    if (over > 0) menu.style.top = `${menu.offsetTop - over}px`;
    if (byKey.current) menu.querySelector("button")?.focus();
    byKey.current = false;
  }, [open]);

  return (
    <div
      className="branch"
      onPointerEnter={() => turn(true, OPEN_AFTER)}
      onPointerLeave={() => turn(false, CLOSE_AFTER)}
      onKeyDown={(event) => {
        if (event.key === "ArrowRight" && !open) {
          byKey.current = true;
          setOpen(true);
        } else if (event.key === "ArrowLeft" && open) {
          setOpen(false);
          button.current?.focus();
        }
      }}
    >
      <button
        ref={button}
        type="button"
        role="menuitem"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={(event) => {
          byKey.current = event.detail === 0;
          clearTimeout(timer.current);
          setOpen(true);
        }}
      >
        {label}
        <Icon name="chevron" />
      </button>
      {open && (
        <div ref={box} className="menu twig" role="menu" aria-label={label}>
          {children}
        </div>
      )}
    </div>
  );
}

interface AccountMenuProps {
  at: Point;
  accounts: Account[];
  open: number;
  onJoin: () => void;
  onTerminate: () => void;
  onBrowser: () => void;
  onCopy: (what: Detail, label: string) => void;
  onRemove: () => void;
  onClose: () => void;
}

export function AccountMenu(props: AccountMenuProps) {
  const { at, accounts, open, onJoin, onTerminate, onBrowser, onCopy, onRemove, onClose } = props;
  const { sure, ask, confirm } = useSure();
  const several = accounts.length > 1 ? ` ${accounts.length}` : "";
  const known = accounts.some((account) => account.has_password);
  const secret = SECRET.filter(([what]) => known || what === "cookie");

  const item = (label: string, act: () => void) => (
    <button
      key={label}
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
  const copy = ([what, label]: [Detail, string]) => item(label, () => onCopy(what, label));

  return (
    <Menu at={at} label="Account" takesFocus onClose={onClose}>
      {item(`Join${several && ` with${several}`}`, onJoin)}
      {item("Open in browser", onBrowser)}
      <Branch label="Copy">
        {PLAIN.map(copy)}
        <hr />
        {secret.map(copy)}
      </Branch>
      <hr />
      {open > 0 && (
        <button
          type="button"
          role="menuitem"
          className="danger"
          title="Close Roblox for this account"
          onClick={() => {
            onTerminate();
            onClose();
          }}
        >
          {accounts.length > 1 ? `Terminate ${open}` : "Terminate"}
        </button>
      )}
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

interface SealedMenuProps {
  at: Point;
  open: boolean;
  onTerminate: () => void;
  onUnlock: () => void;
  onCopy: (what: Detail, label: string) => void;
  onClose: () => void;
}

export function SealedMenu(props: SealedMenuProps) {
  const { at, open, onTerminate, onUnlock, onCopy, onClose } = props;
  const item = (label: string, act: () => void, look?: string) => (
    <button
      key={label}
      type="button"
      role="menuitem"
      className={look}
      onClick={() => {
        act();
        onClose();
      }}
    >
      {label}
    </button>
  );

  return (
    <Menu at={at} label="Locked account" takesFocus onClose={onClose}>
      {item("Unlock", onUnlock)}
      <hr />
      {PLAIN.map(([what, label]) => item(`Copy ${lower(label)}`, () => onCopy(what, label)))}
      {open && (
        <>
          <hr />
          {item("Terminate", onTerminate, "danger")}
        </>
      )}
    </Menu>
  );
}

interface GroupMenuProps {
  at: Point;
  lock: "none" | "open" | "shut";
  first: boolean;
  last: boolean;
  folded: boolean;
  onFoldAll: () => void;
  onShift: (by: -1 | 1) => void;
  onLock: () => void;
  onUnlock: () => void;
  onRelease: () => void;
  onClose: () => void;
}

export function GroupMenu(props: GroupMenuProps) {
  const { at, lock, first, last, folded, onFoldAll, onShift } = props;
  const { onLock, onUnlock, onRelease, onClose } = props;
  const item = (label: string, act: () => void, disabled = false) => (
    <button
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
    <Menu at={at} label="Group" takesFocus onClose={onClose}>
      {lock === "shut" ? item("Unlock", onUnlock) : item("Lock group", onLock)}
      {lock === "open" && item("Remove lock", onRelease)}
      {!(first && last) && (
        <>
          <hr />
          {item("Move up", () => onShift(-1), first)}
          {item("Move down", () => onShift(1), last)}
          <hr />
          {item(folded ? "Expand all" : "Collapse all", onFoldAll)}
        </>
      )}
    </Menu>
  );
}

interface ServerMenuProps {
  at: Point;
  joining: number;
  onJoin: () => void;
  onCopyId: () => void;
  onCopyLink: () => void;
  onClose: () => void;
}

export function ServerMenu(props: ServerMenuProps) {
  const { at, joining, onJoin, onCopyId, onCopyLink, onClose } = props;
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
    <Menu at={at} label="Server" takesFocus onClose={onClose}>
      {item(joining > 1 ? `Join with ${joining}` : "Join", onJoin)}
      <hr />
      {item("Copy job ID", onCopyId)}
      {item("Copy link", onCopyLink)}
    </Menu>
  );
}

interface StatusMenuProps {
  at: Point;
  hidden: boolean;
  onHide: () => void;
  onClose: () => void;
}

export function StatusMenu({ at, hidden, onHide, onClose }: StatusMenuProps) {
  return (
    <Menu at={at} label="Status" takesFocus onClose={onClose}>
      <button
        type="button"
        role="menuitem"
        onClick={() => {
          onHide();
          onClose();
        }}
      >
        {hidden ? "Show status" : "Hide status"}
      </button>
    </Menu>
  );
}

interface ThemeMenuProps {
  at: Point;
  own: boolean;
  onEdit: () => void;
  onDuplicate: () => void;
  onExport: () => void;
  onRemove: () => void;
  onClose: () => void;
}

export function ThemeMenu(props: ThemeMenuProps) {
  const { at, own, onEdit, onDuplicate, onExport, onRemove, onClose } = props;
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
    <Menu at={at} label="Theme" takesFocus onClose={onClose}>
      {item(own ? "Edit" : "Customize", onEdit)}
      {own && item("Duplicate", onDuplicate)}
      {item("Export", onExport)}
      {own && (
        <>
          <hr />
          {item("Remove", onRemove)}
        </>
      )}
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
