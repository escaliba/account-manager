import { type KeyboardEvent, type MouseEvent, useRef, useState } from "react";
import type { Account, Avatars, Progress } from "./api";
import type { Group } from "./arrange";
import { Icon } from "./Icon";
import type { Point } from "./Menu";
import { useStored } from "./useStored";

const STATES: Record<Progress["state"], string> = {
  waiting: "Waiting",
  launching: "Launching",
  limited: "Rate limited, retrying",
  done: "Launched",
  failed: "Failed",
  stopped: "Stopped",
};

interface Props {
  groups: Group[];
  avatars: Avatars;
  progress: Record<number, Progress>;
  selected: ReadonlySet<number>;
  searching: boolean;
  hidden: boolean;
  nameOf: (account: Account) => string;
  empty: string | null;
  onSelect: (selected: ReadonlySet<number>) => void;
  onLaunch: (userIds: number[]) => void;
  onMove: (userIds: number[], group: string, before: number | null) => void;
  onMenu: (at: Point) => void;
}

interface Drop {
  group: string;
  before: number | null;
}

export function AccountList(props: Props) {
  const { groups, avatars, progress, selected, searching, hidden, nameOf, empty } = props;
  const { onSelect, onLaunch, onMove, onMenu } = props;
  const [folded, setFolded] = useStored("folded-groups", "[]");
  const [drop, setDrop] = useState<Drop | null>(null);
  const dragged = useRef<number[]>([]);
  const anchor = useRef<number | null>(null);

  const closed = new Set<string>(searching ? [] : (JSON.parse(folded) as string[]));
  const visible = groups
    .filter((group) => !closed.has(group.name))
    .flatMap((group) => group.accounts.map((account) => account.user_id));

  const fold = (name: string) => {
    if (closed.has(name)) closed.delete(name);
    else closed.add(name);
    setFolded(JSON.stringify([...closed]));
  };

  const range = (to: number) => {
    const from = visible.indexOf(anchor.current ?? to);
    const end = visible.indexOf(to);
    const start = from < 0 ? end : from;
    return visible.slice(Math.min(start, end), Math.max(start, end) + 1);
  };

  const pick = (id: number, event: MouseEvent) => {
    if (event.shiftKey) {
      onSelect(new Set(event.ctrlKey ? [...selected, ...range(id)] : range(id)));
      return;
    }
    anchor.current = id;
    if (!event.ctrlKey) {
      onSelect(new Set([id]));
      return;
    }
    const next = new Set(selected);
    if (!next.delete(id)) next.add(id);
    onSelect(next);
  };

  const press = (event: KeyboardEvent) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === "a" && event.ctrlKey) onSelect(new Set(visible));
    else if (event.key === "Escape") onSelect(new Set());
    else if (event.key === "Enter" && selected.size > 0) onLaunch([...selected]);
    else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const step = event.key === "ArrowDown" ? 1 : -1;
      const from = visible.indexOf(anchor.current ?? -1);
      const next = visible[from < 0 ? 0 : Math.max(0, Math.min(visible.length - 1, from + step))];
      if (next === undefined) return;
      anchor.current = next;
      onSelect(new Set([next]));
      document.getElementById(`account-${next}`)?.scrollIntoView({ block: "nearest" });
    } else return;
    event.preventDefault();
  };

  const target = (group: string, before: number | null) => ({
    onDragOver: (event: React.DragEvent) => {
      if (dragged.current.length === 0) return;
      event.preventDefault();
      if (drop?.group !== group || drop.before !== before) setDrop({ group, before });
    },
    onDrop: (event: React.DragEvent) => {
      event.preventDefault();
      if (dragged.current.length > 0) onMove(dragged.current, group, before);
      dragged.current = [];
      setDrop(null);
    },
  });

  const row = (account: Account) => {
    const id = account.user_id;
    const now = progress[id];
    const marks = [
      now?.state === "launching" && "launching",
      drop?.before === id && drop.group === account.group && "drop",
    ].filter(Boolean);
    return (
      <li
        key={id}
        id={`account-${id}`}
        role="option"
        aria-selected={selected.has(id)}
        className={marks.join(" ") || undefined}
        title={hidden ? undefined : account.display_name}
        draggable
        onDragStart={(event) => {
          dragged.current = selected.has(id) ? visible.filter((it) => selected.has(it)) : [id];
          event.dataTransfer.effectAllowed = "move";
          event.dataTransfer.setData("text/plain", nameOf(account));
        }}
        onDragEnd={() => {
          dragged.current = [];
          setDrop(null);
        }}
        {...target(account.group, id)}
        onClick={(event) => pick(id, event)}
        onContextMenu={(event) => {
          if (!selected.has(id)) {
            anchor.current = id;
            onSelect(new Set([id]));
          }
          onMenu({ x: event.clientX, y: event.clientY });
        }}
      >
        <span className="face">
          {avatars[id] ? (
            <img src={avatars[id]} alt="" draggable={false} />
          ) : (
            nameOf(account).charAt(0).toUpperCase()
          )}
        </span>
        <span className="who">
          {nameOf(account)}
          {!hidden && account.alias && <i>{account.alias}</i>}
        </span>
        <span className="note">
          {now && (
            <span className={now.state === "failed" ? "failed" : undefined}>
              {(now.state === "failed" && now.message) || STATES[now.state]}
            </span>
          )}
          {(!now || now.state === "failed") && account.description}
        </span>
      </li>
    );
  };
  return (
    <ul role="listbox" aria-label="Accounts" aria-multiselectable tabIndex={0} onKeyDown={press}>
      {groups.map((group) => (
        <li key={group.name} role="presentation" className="group">
          {(groups.length > 1 || closed.has(group.name)) && (
            <button
              type="button"
              className={
                drop?.group === group.name && drop.before === null ? "heading drop" : "heading"
              }
              aria-expanded={!closed.has(group.name)}
              onClick={() => fold(group.name)}
              {...target(group.name, null)}
            >
              <Icon name="chevron" />
              <span>{group.name}</span>
              <b>{group.accounts.length}</b>
            </button>
          )}
          {!closed.has(group.name) && <ul role="group">{group.accounts.map(row)}</ul>}
        </li>
      ))}
      {empty && <li className="empty">{empty}</li>}
    </ul>
  );
}
