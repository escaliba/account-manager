import {
  type FormEvent,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AccountList, describe } from "./AccountList";
import {
  type Account,
  type Avatars,
  type Busy,
  type Detail,
  type Game,
  type Games,
  type Layout,
  type Listing,
  type Lock,
  type Looks,
  type Named,
  type Progress,
  type Status,
  addByLogin,
  addFavorite,
  arrangeWindows,
  copyFromAccounts,
  editAccount,
  follow,
  hideNames,
  join,
  joinDiscord,
  listAccounts,
  loadGames,
  loadStatus,
  lock as lockUp,
  lockGroup,
  minimizeWindows,
  moveAccounts,
  onAccountsChanged,
  onLaunch,
  onLocked,
  openBrowser,
  placeInfo,
  refreshAvatars,
  refreshGames,
  removeAccounts,
  removeFavorite,
  renameFavorite,
  saveLooks,
  setLayout as saveLayout,
  start,
  stopLaunches,
  terminate,
} from "./api";
import { type Group, SORTS, type Sort, arrange, moved } from "./arrange";
import { Clients } from "./Clients";
import { Details } from "./Details";
import { GamesView } from "./GamesView";
import { Icon } from "./Icon";
import { ImportPanel } from "./ImportPanel";
import logo from "./logo.png";
import {
  AccountMenu,
  GroupMenu,
  type Point,
  SealedMenu,
  StatusMenu,
  type TextField,
  TextMenu,
  lower,
} from "./Menu";
import { ServersView } from "./ServersView";
import { SettingsView } from "./SettingsView";
import { TITLE, chosenOf, wear } from "./theme";
import { TitleBar } from "./TitleBar";
import { Unlock, UnlockDialog } from "./Unlock";
import { useActivity } from "./useActivity";
import { useStored } from "./useStored";
import "./App.css";

const STATUS_INTERVAL = 2000;
const NOTICE_TIME = 4000;
const PROBLEM_TIME = 12000;
const LOOKUP_DELAY = 350;
const CANCEL_DELAY = 400;
const SAVE_DELAY = 400;
const NO_LOCK: Lock = {
  has_password: false,
  app_locked: false,
  locked: false,
  whole_app: false,
  groups: [],
  hello: false,
};
const NO_LAYOUT: Layout = { order: [], folded: [] };
const NO_LOOKS: Looks = { chosen: "", ground: "", own: [], title: "", size: 100 };
const OLD_FOLDED = "folded-groups";
const SECRETS: Detail[] = ["password", "login", "cookie"];

interface Taken {
  busy: Busy[];
  force: () => void;
}

interface Asking {
  then: () => Promise<void>;
  to?: string;
}

interface Notice {
  text: string;
  failed: boolean;
}

export default function App() {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [stage, setStage] = useState<"starting" | "locked" | "open">("starting");
  const [guard, setGuard] = useState<Lock>(NO_LOCK);
  const [layout, setLayout] = useState<Layout>(NO_LAYOUT);
  const [looks, setLooks] = useState<Looks>(NO_LOOKS);
  const [asksPin, setAsksPin] = useState(true);
  const [asking, setAsking] = useState<Asking | null>(null);
  const [toLock, setToLock] = useState<{ group: string | null } | null>(null);
  const [toReleases, setToReleases] = useState(0);
  const [groupMenu, setGroupMenu] = useState<{ at: Point; group: Group } | null>(null);
  const [avatars, setAvatars] = useState<Avatars>({});
  const [games, setGames] = useState<Games>({ favorites: [], recent: [] });
  const [progress, setProgress] = useState<Record<number, Progress>>({});
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set());
  const [status, setStatus] = useState<Status | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [view, setView] = useState<"accounts" | "games" | "servers" | "settings">("accounts");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useStored("sort", "custom");
  const [place, setPlace] = useStored("place-id");
  const [job, setJob] = useStored("job-id");
  const [shuffle, setShuffle] = useStored("shuffle");
  const [taken, setTaken] = useState<Taken | null>(null);
  const [username, setUsername] = useStored("follow-user");
  const [missing, setMissing] = useState<"place" | "username" | null>(null);
  const [info, setInfo] = useState<Game | null>(null);
  const [importing, setImporting] = useState(false);
  const [hide, setHide] = useStored("hide-usernames");
  const [quiet, setQuiet] = useStored("hide-status");
  const [menu, setMenu] = useState<Point | null>(null);
  const [sealedMenu, setSealedMenu] = useState<{ at: Point; userId: number } | null>(null);
  const [statusMenu, setStatusMenu] = useState<Point | null>(null);
  const [textMenu, setTextMenu] = useState<{ at: Point; field: TextField } | null>(null);
  const [stoppable, setStoppable] = useState(false);
  const [busy, setBusy] = useState<"login" | "join" | "follow" | null>(null);
  const lastStatus = useRef("");
  const looksTimer = useRef(0);
  const renames = useRef<{ text: string; label: string }[]>([]);
  const placeField = useRef<HTMLInputElement>(null);
  const userField = useRef<HTMLInputElement>(null);

  const say = useCallback((text: string) => setNotice({ text, failed: false }), []);
  const complain = useCallback((error: unknown) => {
    setNotice({ text: String(error), failed: true });
  }, []);

  const show = useCallback(({ accounts, lock, layout }: Listing) => {
    const locked = lock.app_locked;
    setAccounts(accounts);
    setGuard(lock);
    setLayout(layout);
    setStage(locked ? "locked" : "open");
    const old = localStorage.getItem(OLD_FOLDED);
    if (old === null || locked) return;
    // older versions kept group names here in plain text
    localStorage.removeItem(OLD_FOLDED);
    const next = { ...layout, folded: JSON.parse(old) as string[] };
    setLayout(next);
    saveLayout(next).catch(() => undefined);
  }, []);

  const refresh = useCallback(async () => {
    try {
      show(await listAccounts());
    } catch (error) {
      complain(error);
    }
  }, [show, complain]);

  const updateAvatars = useCallback(() => {
    refreshAvatars().then(setAvatars, () => undefined);
  }, []);

  const begin = useCallback(async () => {
    try {
      const saved = await start();
      show(saved);
      setAvatars(saved.avatars);
      setGames(saved.games);
      setLooks(saved.looks);
      if (saved.updated) say(`Updated to ${saved.updated}`);
      if (saved.problem) complain(saved.problem);
      if (saved.lock.app_locked) return;
      updateAvatars();
      refreshGames().then(setGames, () => undefined);
    } catch (error) {
      setStage("open");
      complain(error);
    }
  }, [show, say, complain, updateAvatars]);

  const changeLooks = useCallback(
    (next: Looks, typing = false) => {
      setLooks(next);
      clearTimeout(looksTimer.current);
      const save = () =>
        void saveLooks({ ...next, ground: chosenOf(next).window }).catch(complain);
      if (typing) looksTimer.current = window.setTimeout(save, SAVE_DELAY);
      else save();
    },
    [complain],
  );

  useLayoutEffect(() => wear(chosenOf(looks)), [looks]);

  const showGames = useCallback(async () => {
    try {
      setGames(await loadGames());
      refreshGames().then(setGames, () => undefined);
    } catch (error) {
      complain(error);
    }
  }, [complain]);

  const checkStatus = useCallback(() => {
    loadStatus().then(
      (next) => {
        const text = JSON.stringify(next);
        if (text === lastStatus.current) return;
        lastStatus.current = text;
        setStatus(next);
      },
      () => setStatus(null),
    );
  }, []);

  useEffect(() => void begin(), [begin]);

  useEffect(() => {
    if (stage !== "starting") void getCurrentWindow().show();
  }, [stage]);

  useEffect(() => {
    const open = (event: MouseEvent) => {
      event.preventDefault();
      const field = (event.target as Element).closest<TextField>(
        "input:not([type='checkbox'], [type='color'], [type='range']):enabled, textarea:enabled",
      );
      if (field) setTextMenu({ at: { x: event.clientX, y: event.clientY }, field });
    };
    addEventListener("contextmenu", open);
    return () => removeEventListener("contextmenu", open);
  }, []);

  useEffect(() => {
    checkStatus();
    const timer = setInterval(() => !document.hidden && checkStatus(), STATUS_INTERVAL);
    document.addEventListener("visibilitychange", checkStatus);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", checkStatus);
    };
  }, [checkStatus]);

  useEffect(() => {
    const clear = (id: number, ended: Progress) =>
      setProgress((now) => {
        if (now[id] !== ended) return now;
        const { [id]: _, ...rest } = now;
        return rest;
      });
    const launches = onLaunch((next) => {
      setProgress((now) => ({ ...now, [next.user_id]: next }));
      if (next.state === "done") {
        void refresh();
        if (next.message) complain(next.message);
      }
      if (next.state === "done" || next.state === "stopped") {
        setTimeout(() => clear(next.user_id, next), NOTICE_TIME);
      }
    });
    const edits = onAccountsChanged(() => void refresh());
    const locks = onLocked(() => {
      setSelected(new Set());
      setMenu(null);
      setSealedMenu(null);
      setGroupMenu(null);
      setAsking(null);
      setAsksPin(false);
      void refresh();
      checkStatus();
    });
    return () => {
      void locks.then((stop) => stop());
      void launches.then((stop) => stop());
      void edits.then((stop) => stop());
    };
  }, [refresh, checkStatus, complain]);

  useEffect(() => {
    if (stage !== "locked") return;
    setImporting(false);
    setNotice(null);
    setView("accounts");
  }, [stage]);

  useEffect(() => {
    if (!notice) return;
    const time = notice.failed ? PROBLEM_TIME : NOTICE_TIME;
    const timer = setTimeout(() => setNotice(null), time);
    return () => clearTimeout(timer);
  }, [notice]);

  const held = Object.values(progress).some(
    (it) => it.state === "waiting" || it.state === "limited",
  );
  useEffect(() => {
    if (!held) return setStoppable(false);
    const timer = setTimeout(() => setStoppable(true), CANCEL_DELAY);
    return () => clearTimeout(timer);
  }, [held]);

  useEffect(() => setInfo(null), [place]);

  useEffect(() => {
    let current = true;
    const timer = setTimeout(() => {
      placeInfo(place).then(
        (game) => current && setInfo(game),
        () => undefined,
      );
    }, LOOKUP_DELAY);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [place, games]);

  const groups = useMemo(
    () => arrange(accounts, guard, layout, query, sort as Sort),
    [accounts, guard, layout, query, sort],
  );
  const all = useMemo(
    () => arrange(accounts, guard, layout, "", "custom"),
    [accounts, guard, layout],
  );
  const names = useMemo(() => all.map((group) => group.name), [all]);
  const numbered = useMemo(
    () => all.flatMap((it) => [...it.accounts, ...it.sealed]).map((it) => it.user_id),
    [all],
  );
  const groupNames = useMemo(
    () => [...new Set(accounts.map((account) => account.group))].sort(),
    [accounts],
  );
  const picked = groups
    .flatMap((group) => group.accounts)
    .filter((account) => selected.has(account.user_id));
  const chosen = picked.length === 0 && accounts.length === 1 ? accounts : picked;

  const hidden = hide === "yes";
  useActivity();
  useEffect(() => void hideNames(hidden, numbered), [hidden, numbered]);
  const nameOf = useCallback(
    ({ user_id, username, alias }: Named & { alias?: string }) => {
      if (!hidden) return username;
      return alias || `Account ${numbered.indexOf(user_id) + 1}`;
    },
    [numbered, hidden],
  );

  const placeKey = info?.text ?? place.trim();
  const starred = games.favorites.some((game) => game.text === placeKey);
  const live = status?.live ?? {};
  const serverLink = /privateServerLinkCode=|linkCode=|\/share/i.test(place);
  const shuffling = shuffle === "yes" && !serverLink;
  useEffect(() => setTaken(null), [place, job, shuffle, username, selected, stage]);

  const attempt = async (key: typeof busy, work: () => Promise<void>) => {
    setBusy(key);
    setNotice(null);
    try {
      await work();
    } catch (error) {
      complain(error);
    } finally {
      setBusy(null);
    }
  };

  const send = (
    key: "join" | "follow",
    userIds: number[],
    go: (userIds: number[], force: boolean) => Promise<Busy[]>,
  ) => {
    const run = (ids: number[], force: boolean) =>
      attempt(key, async () => {
        setTaken(null);
        const busy = await go(ids, force);
        if (busy.length === 0) return;
        const left = busy.map((it) => it.user_id);
        setTaken({ busy, force: () => void run(left, true) });
      });
    void run(userIds, false);
  };

  const launch = (userIds: number[], server?: { place: string; job: string }) => {
    if (userIds.length === 0) return complain("Pick an account first");
    if (!server && !place.trim() && (shuffling || !job.includes("roblox.com/"))) {
      setMissing("place");
      placeField.current?.focus();
      return;
    }
    const typed = { place, job: serverLink || shuffling ? "" : job };
    const to = server ?? typed;
    send("join", userIds, async (ids, force) => {
      const busy = await join(ids, to.place, to.job, !server && shuffling, force);
      setGames(await loadGames());
      refreshGames().then(setGames, () => undefined);
      return busy;
    });
  };

  const pickServer = (jobId: string, placeId: number | null) => {
    if (placeId !== null && String(placeId) !== placeKey) setPlace(String(placeId));
    setJob(jobId);
    setShuffle("");
  };

  const submitFollow = (event: FormEvent) => {
    event.preventDefault();
    if (chosen.length === 0) return complain("Pick an account first");
    if (!username.trim()) {
      setMissing("username");
      userField.current?.focus();
      return;
    }
    const ids = chosen.map((account) => account.user_id);
    send("follow", ids, (left, force) => follow(left, username, force));
  };

  const brought = async (fresh: number, known: number) => {
    await refresh();
    checkStatus();
    updateAvatars();
    say(known > 0 ? `Added ${fresh}, ${known} already here` : `Added ${fresh}`);
  };

  const added = async (fresh: Account[]) => {
    const ids = new Set(fresh.map((account) => account.user_id));
    const again = accounts.filter((account) => ids.has(account.user_id)).length === ids.size;
    setProgress((now) =>
      Object.fromEntries(
        Object.entries(now).filter(([id, it]) => it.state !== "failed" || !ids.has(Number(id))),
      ),
    );
    await refresh();
    checkStatus();
    updateAvatars();
    setSelected(ids);
    const one = fresh.length === 1 && !hidden;
    const who = one ? fresh[0].username : `${fresh.length}`;
    say(again && ids.size > 0 ? `Logged in ${who} again` : `Added ${who}`);
  };

  const browse = () => {
    openBrowser(picked.map((account) => account.user_id)).catch(complain);
  };

  const copy = async (ids: number[], what: Detail, label: string) => {
    try {
      const count = await copyFromAccounts(ids, what);
      const part = count < ids.length ? ` from ${count} of ${ids.length}` : "";
      say(`Copied ${lower(label)}${part}${SECRETS.includes(what) ? ", clears in a minute" : ""}`);
    } catch (error) {
      complain(error);
    }
  };

  const edit = useCallback(
    (userId: number, alias: string, description: string) => {
      setAccounts((now) =>
        now.map((account) =>
          account.user_id === userId ? { ...account, alias, description } : account,
        ),
      );
      editAccount(userId, alias, description).catch((error) => {
        complain(error);
        void refresh();
      });
    },
    [complain, refresh],
  );

  const move = async (userIds: number[], group: string, before: number | null) => {
    try {
      await moveAccounts(userIds, group, sort === "custom" ? before : null);
    } catch (error) {
      complain(error);
    }
    await refresh();
  };

  const labelOf = (userId: number | null) => {
    const locked = guard.groups.flatMap((group) => group.accounts);
    const account = [...accounts, ...locked].find((it) => it.user_id === userId);
    return account ? nameOf(account) : "Unknown account";
  };
  const whose = (userIds: number[]) => {
    if (userIds.length > 1) return `${userIds.length} accounts`;
    return labelOf(userIds[0]);
  };
  const clients = status?.clients ?? [];
  const clientsOf = (userIds: number[]) =>
    clients.filter((it) => it.user_id !== null && userIds.includes(it.user_id));
  const running = clientsOf(picked.map((account) => account.user_id));
  const moveWindows = async (done: string, move: () => Promise<number>) => {
    try {
      const count = await move();
      say(`${done} ${count} ${count === 1 ? "window" : "windows"}`);
    } catch (error) {
      complain(error);
    }
  };

  const closeRoblox = async (processIds: number[]) => {
    const [first] = clients.filter((it) => processIds.includes(it.process_id));
    try {
      const count = await terminate(processIds);
      say(`Terminated ${count > 1 ? `${count} instances` : labelOf(first?.user_id ?? null)}`);
    } catch (error) {
      complain(error);
    }
    checkStatus();
  };

  const remove = async () => {
    const names = picked.length === 1 ? nameOf(picked[0]) : `${picked.length} accounts`;
    try {
      await removeAccounts(picked.map((account) => account.user_id));
      setSelected(new Set());
      say(`Removed ${names}`);
    } catch (error) {
      complain(error);
    }
    await refresh();
  };

  const star = async (text: string, add: boolean) => {
    try {
      await (add ? addFavorite(text) : removeFavorite(text));
    } catch (error) {
      complain(error);
    }
    await showGames();
  };

  const rename = async (text: string, label: string) => {
    try {
      const before = await renameFavorite(text, label);
      renames.current.push({ text, label: before ?? "" });
    } catch (error) {
      complain(error);
    }
    await showGames();
  };

  const undoRename = async () => {
    const last = renames.current.pop();
    if (!last) return;
    await renameFavorite(last.text, last.label).catch(complain);
    await showGames();
  };

  const change = (part: Partial<Layout>) => {
    const next = { ...layout, ...part };
    setLayout(next);
    saveLayout(next).catch((error) => {
      complain(error);
      void refresh();
    });
  };

  const allFolded = names.every((name) => layout.folded.includes(name));

  const shift = (group: string, by: -1 | 1) => {
    const to = names.indexOf(group) + by;
    if (to >= 0 && to < names.length) change({ order: moved(names, group, to) });
  };

  const lockThis = async (group: string) => {
    if (!guard.has_password) {
      setToLock({ group });
      setView("settings");
      return;
    }
    const lockIt = async () => {
      try {
        await lockGroup(group, true);
        await lockUp(true);
        say(`Locked ${group}`);
      } catch (error) {
        complain(error);
        await refresh();
      }
    };
    if (guard.locked) setAsking({ then: () => begin().then(lockIt) });
    else await lockIt();
  };

  const open = (userId: number | null) => {
    const then = async () => {
      await begin();
      if (userId !== null) setSelected(new Set([userId]));
    };
    setAsking({ then });
  };

  const releaseThis = async (group: string) => {
    try {
      await lockGroup(group, false);
      say(`${group} opens without the password now`);
    } catch (error) {
      complain(error);
    }
    await refresh();
  };

  const unlocked = async () => {
    const next = asking;
    setAsking(null);
    await next?.then();
  };

  const passwordSaved = async () => {
    const group = toLock?.group ?? null;
    setToLock(null);
    try {
      if (group !== null) {
        await lockGroup(group, true);
        await lockUp(true);
        setView("accounts");
        say(`Locked ${group}`);
      } else setNotice(null);
    } catch (error) {
      complain(error);
    }
    await refresh();
  };

  const pressLock = () => {
    const [first] = guard.groups;
    if (!guard.has_password) {
      setToLock({ group: null });
      setView("settings");
    } else if (guard.whole_app) lockUp().catch(complain);
    else if (guard.locked && first) open(null);
    else if (first) lockUp().catch(complain);
    else {
      setView("accounts");
      complain("Right-click a group to lock it");
    }
  };

  const closeStatusMenu = useCallback(() => setStatusMenu(null), []);
  const closeMenu = useCallback(() => setMenu(null), []);
  const closeSealedMenu = useCallback(() => setSealedMenu(null), []);
  const closeTextMenu = useCallback(() => setTextMenu(null), []);
  const closeImport = useCallback(() => setImporting(false), []);
  const stopAsking = useCallback(() => setAsking(null), []);
  const closeGroupMenu = useCallback(() => setGroupMenu(null), []);
  const closeSettings = useCallback(() => {
    setToLock(null);
    setToReleases(0);
    setView("accounts");
  }, []);
  const settingsSaved = () => {
    setNotice(null);
    checkStatus();
  };

  const question = (all: Busy[]) => {
    const sure = all.filter((it) => it.sure);
    const about = sure.length > 0 ? sure : all;
    const first = accounts.find((account) => account.user_id === about[0].user_id);
    const name = first ? nameOf(first) : "That account";
    const many = about.length > 1;
    const who = many ? `${name} and ${about.length - 1} more` : name;
    if (sure.length === 0) return `Can't tell if ${who} ${many ? "are" : "is"} in a game right now.`;
    const where = (!many && about[0].game) || "a game";
    const rest = all.length > sure.length ? `, and ${all.length - sure.length} can't be checked` : "";
    return `${who} ${many ? "are" : "is"} in ${where} elsewhere${rest}. Joining disconnects them.`;
  };

  const launchesIn = (state: Progress["state"]) =>
    Object.values(progress).flatMap((it) => (it.state === state ? [it.user_id] : []));
  const [launching, limited, waiting, done, stopped] = (
    ["launching", "limited", "waiting", "done", "stopped"] as const
  ).map(launchesIn);
  const isLaunching = launching.length + limited.length + waiting.length > 0;
  const launchText = isLaunching
    ? [
        launching.length > 0 && `Launching ${whose(launching)}`,
        limited.length > 0 && "Rate limited, retrying",
        waiting.length > 0 && `${waiting.length} waiting`,
      ]
        .filter(Boolean)
        .join(", ")
    : done.length > 0
      ? `Launched ${whose(done)}`
      : stopped.length > 0 && `Stopped ${whose(stopped)}`;

  const message = (
    <p role="status" className={notice?.failed ? "failed" : undefined}>
      {notice?.text}
    </p>
  );
  const launches = (
    <span role="status" className="launches" title={launchText || undefined}>
      {launchText}
    </span>
  );
  const fresh = status?.update && (
    <button
      type="button"
      className="fresh"
      title="See what's new"
      onClick={() => {
        setToLock(null);
        setToReleases((now) => now + 1);
        setView("settings");
      }}
    >
      {status.update} is ready
    </button>
  );
  const opened = (
    <Clients
      clients={clients}
      avatars={avatars}
      labelOf={labelOf}
      onArrange={() => void moveWindows("Arranged", arrangeWindows)}
      onMinimize={() => void moveWindows("Minimized", minimizeWindows)}
      onTerminate={(processIds) => void closeRoblox(processIds)}
    />
  );
  const inRow = quiet !== "" && view === "accounts" && !importing;
  const trouble = Boolean(status && ((status.multi && !status.ready) || status.api_problem));
  const news =
    clients.length > 0 ||
    Boolean(launchText || status?.update || (view !== "accounts" && notice?.failed));
  const slim = quiet !== "" && !trouble && (inRow || !news);
  const statusMenuAt = (event: React.MouseEvent) => {
    event.preventDefault();
    setStatusMenu({ x: event.clientX, y: event.clientY });
  };
  const empty = groups.length > 0 ? null : query ? "Nothing found" : "No accounts";

  return (
    <>
      <TitleBar
        title={looks.title.trim() || TITLE}
        locked={stage !== "open"}
        groupsLocked={guard.locked && !guard.whole_app && guard.groups.length > 0}
        hidden={hidden}
        settingsOpen={view === "settings"}
        onDiscord={() => void joinDiscord().catch(complain)}
        onLock={pressLock}
        onHide={() => setHide(hidden ? "" : "yes")}
        onSettings={() => {
          setToLock(null);
          setToReleases(0);
          setAsking(null);
          setView((now) => (now === "settings" ? "accounts" : "settings"));
        }}
      />
      {stage === "starting" ? (
        <main />
      ) : stage === "locked" ? (
        <main className="locked">
          <img src={logo} alt="" draggable={false} />
          <Unlock pin={guard.hello} askPin={asksPin} onUnlocked={begin} />
        </main>
      ) : view === "settings" ? (
        <SettingsView
          key={toLock ? "password" : `releases-${toReleases}`}
          opens={toLock ? "security" : toReleases > 0 ? "releases" : null}
          playing={clients.length > 0}
          problem={status?.api_problem ?? null}
          lock={guard}
          looks={looks}
          onLooks={changeLooks}
          setsPassword={toLock !== null}
          forGroup={toLock?.group ?? null}
          hidden={hidden}
          statusHidden={quiet !== ""}
          onHideStatus={(hide) => setQuiet(hide ? "yes" : "")}
          covered={asking !== null}
          onUnlock={(then) => setAsking({ then })}
          onError={complain}
          onSaved={settingsSaved}
          onLockChanged={refresh}
          onPassword={passwordSaved}
          onRestored={begin}
          onClose={closeSettings}
        />
      ) : (
        <main inert={asking !== null}>
          {view === "games" ? (
            <GamesView
              games={games}
              onPick={(game) => {
                setPlace(game.text);
                setJob("");
                setMissing(null);
                setView("accounts");
              }}
              onStar={(game, add) => void star(game.text, add)}
              onRename={(game, label) => void rename(game.text, label)}
              onUndo={() => void undoRename()}
              onClose={() => setView("accounts")}
            />
          ) : view === "servers" ? (
            <ServersView
              place={place}
              picked={shuffling ? "" : job}
              whoIn={(jobId) =>
                accounts.filter((it) => live[it.user_id]?.job_id === jobId).map(nameOf)
              }
              userIds={chosen.map((account) => account.user_id)}
              onPick={(jobId, placeId) => {
                pickServer(jobId, placeId);
                setView("accounts");
              }}
              onJoin={(jobId, placeId) => {
                pickServer(jobId, placeId);
                launch(
                  chosen.map((account) => account.user_id),
                  { place: placeId === null ? place : String(placeId), job: jobId },
                );
              }}
              onError={complain}
              onClose={() => setView("accounts")}
            />
          ) : (
            <div className="pane">
              <div className="tools">
                <input
                  value={query}
                  placeholder="Search"
                  aria-label="Search accounts"
                  spellCheck={false}
                  onChange={(event) => setQuery(event.target.value)}
                  onKeyDown={(event) => event.key === "Escape" && setQuery("")}
                />
                <select
                  value={sort}
                  aria-label="Sort by"
                  title="Sort by"
                  onChange={(event) => setSort(event.target.value)}
                >
                  {Object.entries(SORTS).map(([key, label]) => (
                    <option key={key} value={key}>
                      {label}
                    </option>
                  ))}
                </select>
              </div>
              <AccountList
                live={live}
                groups={groups}
                avatars={avatars}
                progress={progress}
                selected={selected}
                searching={query.trim() !== ""}
                hidden={hidden}
                nameOf={nameOf}
                empty={empty}
                names={names}
                folded={layout.folded}
                onOrder={(order) => change({ order })}
                onFold={(folded) => change({ folded })}
                onUnlock={open}
                onGroupMenu={(at, group) => setGroupMenu({ at, group })}
                onSelect={setSelected}
                onLaunch={launch}
                onMove={(ids, group, before) => void move(ids, group, before)}
                onMenu={setMenu}
                onSealedMenu={(at, userId) => setSealedMenu({ at, userId })}
              />
              <ImportPanel
                open={importing}
                hidden={hidden}
                locked={guard.locked}
                notice={message}
                onAdded={added}
                onBrought={brought}
                onUnlock={(then) => setAsking({ then: () => begin().then(then), to: "import" })}
                onError={complain}
                onClose={closeImport}
              />
              {!importing && (
                <div className="actions" onContextMenu={inRow ? statusMenuAt : undefined}>
                  <button
                    type="button"
                    disabled={busy === "login"}
                    onClick={() => void attempt("login", async () => added([await addByLogin()]))}
                  >
                    {busy === "login" ? "Waiting" : "Log in"}
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      setNotice(null);
                      setImporting(true);
                    }}
                  >
                    Import
                  </button>
                  {inRow && launchText && !notice?.failed ? launches : message}
                  {inRow && !launchText && fresh}
                  {inRow && clients.length > 0 && opened}
                </div>
              )}
            </div>
          )}

          <div className="side">
            <section className="play">
              <form
                id="join"
                onSubmit={(event) => {
                  event.preventDefault();
                  launch(chosen.map((account) => account.user_id));
                }}
              >
                <h2>{info ? info.name : "Place"}</h2>
                <div className="tools">
                  <span className="starred">
                    <input
                      ref={placeField}
                      className={missing === "place" ? "missing" : undefined}
                      value={place}
                      placeholder="Place ID or server link"
                      aria-label="Place ID or server link"
                      spellCheck={false}
                      onChange={(event) => {
                        setPlace(event.target.value);
                        setMissing(null);
                        setView((now) => (now === "servers" ? "accounts" : now));
                      }}
                    />
                    <button
                      type="button"
                      className="bare star"
                      aria-label="Favorite this game"
                      aria-pressed={starred}
                      title={starred ? "Unfavorite" : "Favorite"}
                      disabled={!place.trim()}
                      onClick={() => void star(placeKey, !starred)}
                    >
                      <Icon name="star" />
                    </button>
                  </span>
                  <button
                    type="button"
                    aria-expanded={view === "games"}
                    onClick={() => {
                      if (view !== "games") void showGames();
                      setView(view === "games" ? "accounts" : "games");
                    }}
                  >
                    Games
                  </button>
                </div>
                <div className="tools">
                  <span className="starred">
                    <input
                      value={serverLink || shuffling ? "" : job}
                      placeholder={
                        serverLink ? "Private server" : shuffling ? "Random server" : "Job ID"
                      }
                      aria-label="Job ID"
                      spellCheck={false}
                      disabled={serverLink || shuffling}
                      onChange={(event) => setJob(event.target.value)}
                    />
                    <button
                      type="button"
                      className="bare shuffle"
                      aria-label="Random server"
                      aria-pressed={shuffling}
                      title={shuffling ? "Random server on" : "Random server for each account"}
                      disabled={serverLink}
                      onClick={() => setShuffle(shuffling ? "" : "yes")}
                    >
                      <Icon name="shuffle" />
                    </button>
                  </span>
                  <button
                    type="button"
                    aria-expanded={view === "servers"}
                    disabled={serverLink || !place.trim()}
                    onClick={() => setView((now) => (now === "servers" ? "accounts" : "servers"))}
                  >
                    Servers
                  </button>
                </div>
              </form>
              <form className="tools" onSubmit={submitFollow}>
                <input
                  ref={userField}
                  className={missing === "username" ? "missing" : undefined}
                  value={username}
                  placeholder="Username"
                  aria-label="Username to follow"
                  spellCheck={false}
                  onChange={(event) => {
                    setUsername(event.target.value);
                    setMissing(null);
                  }}
                />
                <button type="submit" disabled={busy === "follow"}>
                  Follow
                </button>
              </form>
              {taken && (
                <div className="taken">
                  <p role="alert">{question(taken.busy)}</p>
                  <div className="keys">
                    <button type="button" onClick={() => setTaken(null)}>
                      Don't join
                    </button>
                    <button type="button" className="final" onClick={taken.force}>
                      Join anyway
                    </button>
                  </div>
                </div>
              )}
              {(!taken || stoppable) && (
                <div className="tools">
                  {!taken && (
                    <button type="submit" form="join" className="main" disabled={busy === "join"}>
                      {chosen.length > 1 ? `Join with ${chosen.length}` : "Join"}
                    </button>
                  )}
                  {stoppable && (
                    <button
                      type="button"
                      title="Cancel the accounts that haven't launched yet"
                      onClick={() => void stopLaunches()}
                    >
                      Cancel
                    </button>
                  )}
                </div>
              )}
            </section>
            <Details
              accounts={picked}
              doing={picked.length === 1 ? describe(live[picked[0].user_id]) : null}
              groups={groupNames}
              nameOf={nameOf}
              onEdit={edit}
              onGroup={(group) => {
                const ids = picked.map((account) => account.user_id);
                void move(ids, group, null);
              }}
              onBrowser={browse}
              onRemove={() => void remove()}
            />
          </div>
        </main>
      )}

      {stage !== "locked" && (
        <footer
          className={[isLaunching && "launching", slim && "slim"].filter(Boolean).join(" ")}
          onContextMenu={statusMenuAt}
        >
          {(!quiet || (status?.multi && !status.ready)) && (
            <span className={status?.ready ? "ready" : undefined}>
              {status && !status.multi
                ? "Multi off"
                : status && !status.ready
                  ? "Quit Roblox first"
                  : "Multi ready"}
            </span>
          )}
          {status?.api_port && (!quiet || status.api_problem) && (
            <span className={status.api_problem ? undefined : "ready"}>
              {status.api_problem ?? `API ${status.api_port}`}
            </span>
          )}
          {!inRow && fresh}
          {view !== "accounts" && notice?.failed && <span className="failed">{notice.text}</span>}
          {!inRow && launches}
          {!inRow && (!quiet || clients.length > 0) && opened}
        </footer>
      )}

      {asking && (
        <UnlockDialog
          title={
            guard.groups.length === 0
              ? "App password"
              : `Unlock ${
                  guard.groups.length === 1
                    ? guard.groups[0].name
                    : `${guard.groups.length} groups`
                }${asking.to ? ` to ${asking.to}` : ""}`
          }
          pin={guard.hello}
          onUnlocked={unlocked}
          onClose={stopAsking}
        />
      )}
      {statusMenu && (
        <StatusMenu
          at={statusMenu}
          hidden={quiet !== ""}
          onHide={() => setQuiet(quiet ? "" : "yes")}
          onClose={closeStatusMenu}
        />
      )}
      {groupMenu && (
        <GroupMenu
          at={groupMenu.at}
          lock={groupMenu.group.lock}
          first={names[0] === groupMenu.group.name}
          last={names[names.length - 1] === groupMenu.group.name}
          folded={allFolded}
          onFoldAll={() => change({ folded: allFolded ? [] : names })}
          onShift={(by) => shift(groupMenu.group.name, by)}
          onLock={() => void lockThis(groupMenu.group.name)}
          onUnlock={() => open(null)}
          onRelease={() => void releaseThis(groupMenu.group.name)}
          onClose={closeGroupMenu}
        />
      )}
      {sealedMenu && (
        <SealedMenu
          at={sealedMenu.at}
          open={clientsOf([sealedMenu.userId]).length > 0}
          onTerminate={() =>
            void closeRoblox(clientsOf([sealedMenu.userId]).map((it) => it.process_id))
          }
          onUnlock={() => open(sealedMenu.userId)}
          onCopy={(what, label) => void copy([sealedMenu.userId], what, label)}
          onClose={closeSealedMenu}
        />
      )}
      {menu && picked.length > 0 && (
        <AccountMenu
          at={menu}
          accounts={picked}
          open={running.length}
          onTerminate={() => void closeRoblox(running.map((it) => it.process_id))}
          onJoin={() => launch(picked.map((account) => account.user_id))}
          onBrowser={browse}
          onCopy={(what, label) =>
            void copy(
              picked.map((account) => account.user_id),
              what,
              label,
            )
          }
          onRemove={() => void remove()}
          onClose={closeMenu}
        />
      )}
      {textMenu && <TextMenu at={textMenu.at} field={textMenu.field} onClose={closeTextMenu} />}
    </>
  );
}
