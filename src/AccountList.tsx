import { type KeyboardEvent, type MouseEvent, useRef, useState } from "react";
import type { Account, Avatars, Live, Progress } from "./api";
import { type Group, moved } from "./arrange";
import { Icon } from "./Icon";
import type { Point } from "./Menu";
import { Unlock } from "./Unlock";

const STATES: Record<Progress["state"], string> = {
  waiting: "Waiting",
  launching: "Launching",
  limited: "Rate limited, retrying",
  done: "Launched",
  failed: "Failed",
  stopped: "Stopped",
};

const DOING: Record<Live["state"], string> = {
  unknown: "Status unknown",
  offline: "Offline",
  online: "Online",
  playing: "Playing",
  studio: "In Studio",
};

const DOTS: Live["state"][] = ["online", "playing", "studio"];

export function describe(live: Live | undefined): string | null {
  if (!live) return null;
  const doing = DOING[live.state];
  if (live.state !== "playing") return doing;
  return `${live.game ?? doing}${live.here ? "" : ", elsewhere"}`;
}

interface Props {
  live: Record<string, Live>;
  groups: Group[];
  avatars: Avatars;
  progress: Record<number, Progress>;
  selected: ReadonlySet<number>;
  searching: boolean;
  hidden: boolean;
  nameOf: (account: Account) => string;
  empty: string | null;
  asking: string | null;
  pin: boolean;
  names: string[];
  folded: string[];
  onOrder: (names: string[]) => void;
  onFold: (folded: string[]) => void;
  onAsk: (group: string | null) => void;
  onUnlocked: () => Promise<void>;
  onGroupMenu: (at: Point, group: Group) => void;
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
  const { live, groups, avatars, progress, selected, searching, hidden, nameOf, empty } = props;
  const { asking, onAsk, onUnlocked, onGroupMenu, onSelect, onLaunch, onMove, onMenu } = props;
  const { pin, names, folded, onOrder, onFold } = props;
  const [drop, setDrop] = useState<Drop | null>(null);
  const [carried, setCarried] = useState<string | null>(null);
  const [spot, setSpot] = useState<number | null>(null);
  const dragged = useRef<number[]>([]);
  const anchor = useRef<number | null>(null);

  const closed = new Set<string>(searching ? [] : folded);
  const visible = groups
    .filter((group) => !closed.has(group.name))
    .flatMap((group) => group.accounts.map((account) => account.user_id));

  const fold = (name: string) => {
    if (searching) return;
    onFold(closed.has(name) ? folded.filter((it) => it !== name) : [...folded, name]);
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

  const letGo = () => {
    setCarried(null);
    setSpot(null);
  };

  const order = {
    onDragOver: (event: React.DragEvent) => {
      if (carried === null) return;
      event.preventDefault();
      const boxes = [...event.currentTarget.children].map((it) => it.getBoundingClientRect());
      const next = boxes.filter((box) => event.clientY > box.top + box.height / 2).length;
      const from = names.indexOf(carried);
      setSpot(next === from || next === from + 1 ? null : next);
    },
    onDrop: () => {
      if (carried !== null && spot !== null) {
        const to = spot > names.indexOf(carried) ? spot - 1 : spot;
        onOrder(moved(names, carried, to));
      }
      letGo();
    },
  };

  const handle = (group: string) => ({
    draggable: names.length > 1 && !searching,
    onDragStart: (event: React.DragEvent) => {
      event.dataTransfer.effectAllowed = "move";
      event.dataTransfer.setData("text/plain", group);
      // folding the list right here would end the drag
      setTimeout(() => setCarried(group));
    },
    onDragEnd: () => setTimeout(letGo),
  });

  const looks = (group: string, index: number) => {
    const side = spot === index ? "above" : spot === index + 1 && spot === names.length && "below";
    return ["group", carried === group && "carried", side].filter(Boolean).join(" ");
  };

  const row = (account: Account) => {
    const id = account.user_id;
    const now = progress[id];
    const doing = live[id];
    const problem = (now?.state === "failed" && now.message) || (!now && doing?.note);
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
        title={describe(doing) ?? undefined}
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
        <span className="photo">
          <span className="face">
            {avatars[id] ? (
              <img src={avatars[id]} alt="" draggable={false} />
            ) : (
              nameOf(account).charAt(0).toUpperCase()
            )}
          </span>
          {doing && DOTS.includes(doing.state) && (
            <span className={`dot ${doing.state}`} role="img" aria-label={DOING[doing.state]} />
          )}
        </span>
        <span className="who">
          {nameOf(account)}
          {!hidden && account.alias && <i>{account.alias}</i>}
        </span>
        <span className="note">
          {problem ? (
            <span className="failed">{problem}</span>
          ) : (
            now && <span>{STATES[now.state]}</span>
          )}
          {(!now || now.state === "failed") && account.description}
        </span>
      </li>
    );
  };
  return (
    <ul
      role="listbox"
      aria-label="Accounts"
      aria-multiselectable
      tabIndex={0}
      onKeyDown={press}
      {...order}
    >
      {groups.map((group, index) => (
        <li key={group.name} role="presentation" className={looks(group.name, index)}>
          {group.lock === "shut" ? (
            <button
              type="button"
              className="heading shut"
              aria-expanded={asking === group.name}
              title="Locked"
              {...handle(group.name)}
              onClick={() => onAsk(asking === group.name ? null : group.name)}
              onContextMenu={(event) =>
                onGroupMenu({ x: event.clientX, y: event.clientY }, group)
              }
            >
              <Icon name="lock" />
              <span>{group.name}</span>
              <b>{group.count}</b>
            </button>
          ) : (
            (groups.length > 1 || closed.has(group.name) || group.lock === "open") && (
              <button
                type="button"
                className={
                  drop?.group === group.name && drop.before === null ? "heading drop" : "heading"
                }
                aria-expanded={!closed.has(group.name)}
                onClick={() => fold(group.name)}
                onContextMenu={(event) =>
                  onGroupMenu({ x: event.clientX, y: event.clientY }, group)
                }
                {...handle(group.name)}
                {...target(group.name, null)}
              >
                <Icon name="chevron" />
                <span>
                  {group.name}
                  {group.lock === "open" && <Icon name="unlocked" />}
                </span>
                <b>{group.count}</b>
              </button>
            )
          )}
          {asking === group.name && carried === null && (
            <Unlock
              pin={pin}
              askPin
              onUnlocked={onUnlocked}
              onCancel={() => onAsk(null)}
            />
          )}
          {group.lock !== "shut" && !closed.has(group.name) && carried === null && (
            <ul role="group">{group.accounts.map(row)}</ul>
          )}
        </li>
      ))}
      {empty && <li className="empty">{empty}</li>}
    </ul>
  );
}
