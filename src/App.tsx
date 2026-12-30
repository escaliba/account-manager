import { type FormEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AccountList } from "./AccountList";
import {
  type Account,
  type Avatars,
  type Detail,
  type Game,
  type Games,
  type Progress,
  type Status,
  addByLogin,
  addFavorite,
  copyFromAccounts,
  editAccount,
  follow,
  join,
  listAccounts,
  loadGames,
  loadStatus,
  lock,
  moveAccounts,
  onAccountsChanged,
  onLaunch,
  openBrowser,
  placeInfo,
  refreshAvatars,
  refreshGames,
  removeAccounts,
  removeFavorite,
  renameFavorite,
  start,
  stopLaunches,
} from "./api";
import { SORTS, type Sort, arrange } from "./arrange";
import { Details } from "./Details";
import { GamesView } from "./GamesView";
import { Icon } from "./Icon";
import { ImportPanel } from "./ImportPanel";
import { LockScreen } from "./LockScreen";
import { AccountMenu, type Point, type TextField, TextMenu } from "./Menu";
import { SettingsView } from "./SettingsView";
import { TitleBar } from "./TitleBar";
import { useStored } from "./useStored";
import "./App.css";

const STATUS_INTERVAL = 2000;
const NOTICE_TIME = 4000;
const PROBLEM_TIME = 12000;
const LOOKUP_DELAY = 350;
const CANCEL_DELAY = 400;
const SECRETS: Detail[] = ["password", "login", "cookie"];

interface Notice {
  text: string;
  failed: boolean;
}

export default function App() {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [stage, setStage] = useState<"starting" | "locked" | "open">("starting");
  const [avatars, setAvatars] = useState<Avatars>({});
  const [games, setGames] = useState<Games>({ favorites: [], recent: [] });
  const [progress, setProgress] = useState<Record<number, Progress>>({});
  const [selected, setSelected] = useState<ReadonlySet<number>>(new Set());
  const [status, setStatus] = useState<Status | null>(null);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [view, setView] = useState<"accounts" | "games" | "settings">("accounts");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useStored("sort", "custom");
  const [place, setPlace] = useStored("place-id");
  const [job, setJob] = useStored("job-id");
  const [username, setUsername] = useStored("follow-user");
  const [missing, setMissing] = useState<"place" | "username" | null>(null);
  const [info, setInfo] = useState<Game | null>(null);
  const [importing, setImporting] = useState(false);
  const [hide, setHide] = useStored("hide-usernames");
  const [menu, setMenu] = useState<Point | null>(null);
  const [textMenu, setTextMenu] = useState<{ at: Point; field: TextField } | null>(null);
  const [stoppable, setStoppable] = useState(false);
  const [busy, setBusy] = useState<"login" | "join" | "follow" | null>(null);
  const placeField = useRef<HTMLInputElement>(null);
  const userField = useRef<HTMLInputElement>(null);

  const say = useCallback((text: string) => setNotice({ text, failed: false }), []);
  const complain = useCallback((error: unknown) => {
    setNotice({ text: String(error), failed: true });
  }, []);

  const refresh = useCallback(async () => {
    try {
      setAccounts(await listAccounts());
    } catch (error) {
      complain(error);
    }
  }, [complain]);

  const updateAvatars = useCallback(() => {
    refreshAvatars().then(setAvatars, () => undefined);
  }, []);

  const begin = useCallback(async () => {
    try {
      const saved = await start();
      setAccounts(saved.accounts);
      setAvatars(saved.avatars);
      setGames(saved.games);
      setStage(saved.locked ? "locked" : "open");
      if (saved.problem) complain(saved.problem);
      if (saved.locked) return;
      updateAvatars();
      refreshGames().then(setGames, () => undefined);
    } catch (error) {
      setStage("open");
      complain(error);
    }
  }, [complain, updateAvatars]);

  const showGames = useCallback(async () => {
    try {
      setGames(await loadGames());
      refreshGames().then(setGames, () => undefined);
    } catch (error) {
      complain(error);
    }
  }, [complain]);

  const checkStatus = useCallback(() => {
    loadStatus().then(setStatus, () => setStatus(null));
  }, []);

  useEffect(() => void begin(), [begin]);

  useEffect(() => {
    if (stage !== "starting") void getCurrentWindow().show();
  }, [stage]);

  useEffect(() => {
    const open = (event: MouseEvent) => {
      event.preventDefault();
      const field = (event.target as Element).closest<TextField>(
        "input:not([type='checkbox']):enabled, textarea:enabled",
      );
      if (field) setTextMenu({ at: { x: event.clientX, y: event.clientY }, field });
    };
    addEventListener("contextmenu", open);
    return () => removeEventListener("contextmenu", open);
  }, []);

  useEffect(() => {
    checkStatus();
    const timer = setInterval(checkStatus, STATUS_INTERVAL);
    return () => clearInterval(timer);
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
    return () => {
      void launches.then((stop) => stop());
      void edits.then((stop) => stop());
    };
  }, [refresh, complain]);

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

  useEffect(() => {
    let current = true;
    setInfo(null);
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

  const groups = useMemo(() => arrange(accounts, query, sort as Sort), [accounts, query, sort]);
  const groupNames = useMemo(
    () => [...new Set(accounts.map((account) => account.group))].sort(),
    [accounts],
  );
  const picked = groups
    .flatMap((group) => group.accounts)
    .filter((account) => selected.has(account.user_id));
  const chosen = picked.length === 0 && accounts.length === 1 ? accounts : picked;

  const hidden = hide === "yes";
  const nameOf = useCallback(
    (account: Account) => {
      if (!hidden) return account.username;
      const place = accounts.findIndex((it) => it.user_id === account.user_id);
      return account.alias || `Account ${place + 1}`;
    },
    [accounts, hidden],
  );

  const placeKey = info?.text ?? place.trim();
  const starred = games.favorites.some((game) => game.text === placeKey);
  const serverLink = /privateServerLinkCode=|linkCode=|\/share/i.test(place);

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

  const launch = (userIds: number[]) => {
    if (userIds.length === 0) return complain("Pick an account first");
    if (!place.trim() && !job.includes("roblox.com/")) {
      setMissing("place");
      placeField.current?.focus();
      return;
    }
    void attempt("join", async () => {
      await join(userIds, place, serverLink ? "" : job);
      setGames(await loadGames());
      refreshGames().then(setGames, () => undefined);
    });
  };

  const submitFollow = (event: FormEvent) => {
    event.preventDefault();
    if (chosen.length === 0) return complain("Pick an account first");
    if (!username.trim()) {
      setMissing("username");
      userField.current?.focus();
      return;
    }
    void attempt("follow", () =>
      follow(
        chosen.map((account) => account.user_id),
        username,
      ),
    );
  };

  const added = async (fresh: Account[]) => {
    await refresh();
    updateAvatars();
    setSelected(new Set(fresh.map((account) => account.user_id)));
    const one = fresh.length === 1 && !hidden;
    say(one ? `Added ${fresh[0].username}` : `Added ${fresh.length}`);
  };

  const browse = () => {
    openBrowser(picked.map((account) => account.user_id)).catch(complain);
  };

  const copy = async (what: Detail, label: string) => {
    try {
      const count = await copyFromAccounts(
        picked.map((account) => account.user_id),
        what,
      );
      const part = count < picked.length ? ` from ${count} of ${picked.length}` : "";
      const name = label.charAt(0).toLowerCase() + label.slice(1);
      say(`Copied ${name}${part}${SECRETS.includes(what) ? ", clears in a minute" : ""}`);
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

  const lockUp = async () => {
    try {
      await lock();
      setSelected(new Set());
      setImporting(false);
      setNotice(null);
      setView("accounts");
      await begin();
    } catch (error) {
      complain(error);
    }
  };

  const closeMenu = useCallback(() => setMenu(null), []);
  const closeTextMenu = useCallback(() => setTextMenu(null), []);
  const closeImport = useCallback(() => setImporting(false), []);
  const closeSettings = useCallback(() => setView("accounts"), []);
  const settingsSaved = () => {
    setNotice(null);
    checkStatus();
  };

  const message = (
    <p role="status" className={notice?.failed ? "failed" : undefined}>
      {notice?.text}
    </p>
  );
  const empty = groups.length > 0 ? null : query ? "Nothing found" : "No accounts";

  return (
    <>
      <TitleBar
        title={stage === "locked" ? "Locked" : view === "settings" ? "Settings" : "Accounts"}
        locked={stage !== "open"}
        canLock={status?.has_password ?? false}
        hidden={hidden}
        settingsOpen={view === "settings"}
        onLock={() => void lockUp()}
        onHide={() => setHide(hidden ? "" : "yes")}
        onSettings={() => setView((now) => (now === "settings" ? "accounts" : "settings"))}
      />
      {stage === "starting" ? (
        <main />
      ) : stage === "locked" ? (
        <LockScreen onUnlocked={begin} />
      ) : view === "settings" ? (
        <SettingsView
          problem={status?.api_problem ?? null}
          hasPassword={status?.has_password ?? false}
          hidden={hidden}
          onError={complain}
          onSaved={settingsSaved}
          onClose={closeSettings}
        />
      ) : (
        <main>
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
              onRename={(game, label) => {
                renameFavorite(game.text, label).then(showGames, complain);
              }}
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
                groups={groups}
                avatars={avatars}
                progress={progress}
                selected={selected}
                searching={query.trim() !== ""}
                hidden={hidden}
                nameOf={nameOf}
                empty={empty}
                onSelect={setSelected}
                onLaunch={launch}
                onMove={(ids, group, before) => void move(ids, group, before)}
                onMenu={setMenu}
              />
              <ImportPanel
                open={importing}
                hidden={hidden}
                notice={message}
                onAdded={added}
                onError={complain}
                onClose={closeImport}
              />
              {!importing && (
                <div className="actions">
                  <button
                    type="button"
                    disabled={busy === "login"}
                    onClick={() => void attempt("login", async () => added([await addByLogin()]))}
                  >
                    {busy === "login" ? "Waiting" : "Log in"}
                  </button>
                  <button type="button" onClick={() => setImporting(true)}>
                    Import
                  </button>
                  {message}
                </div>
              )}
            </div>
          )}

          <div className="side">
            <form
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
                    setView((now) => (now === "games" ? "accounts" : "games"));
                    void showGames();
                  }}
                >
                  Games
                </button>
              </div>
              <input
                value={serverLink ? "" : job}
                placeholder={serverLink ? "Private server" : "Job ID"}
                aria-label="Job ID"
                spellCheck={false}
                disabled={serverLink}
                onChange={(event) => setJob(event.target.value)}
              />
              <div className="tools">
                <button type="submit" className="main" disabled={busy === "join"}>
                  {chosen.length > 1 ? `Join with ${chosen.length}` : "Join"}
                </button>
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
            <Details
              accounts={picked}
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

      <footer>
        <span className={status?.ready ? "ready" : undefined}>
          {status && !status.multi
            ? "Multi off"
            : status && !status.ready
              ? "Quit Roblox first"
              : "Multi ready"}
        </span>
        {status?.api_port && (
          <span className={status.api_problem ? undefined : "ready"}>
            {status.api_problem ?? `API ${status.api_port}`}
          </span>
        )}
        {view !== "accounts" && notice?.failed && <span className="failed">{notice.text}</span>}
        <span className="count">{status?.running ?? 0} open</span>
      </footer>

      {menu && picked.length > 0 && (
        <AccountMenu
          at={menu}
          accounts={picked}
          onJoin={() => launch(picked.map((account) => account.user_id))}
          onBrowser={browse}
          onCopy={(what, label) => void copy(what, label)}
          onRemove={() => void remove()}
          onClose={closeMenu}
        />
      )}
      {textMenu && <TextMenu at={textMenu.at} field={textMenu.field} onClose={closeTextMenu} />}
    </>
  );
}
