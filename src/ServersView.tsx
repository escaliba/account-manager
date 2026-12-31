import { type FormEvent, useCallback, useEffect, useRef, useState } from "react";
import {
  type Found,
  type Looking,
  type Server,
  copyServer,
  findPlayer,
  loadServers,
  onSearch,
  stopSearch,
} from "./api";
import { type Point, ServerMenu } from "./Menu";

const KEPT_FOR = 60_000;

interface Kept {
  servers: Server[];
  next: string | null;
  at: number;
}

const kept = new Map<string, Kept>();

function known(place: string, order: string): Kept | null {
  const recent = (key: string) => {
    const it = kept.get(`${place} ${key}`);
    return it && Date.now() - it.at < KEPT_FOR ? it : null;
  };
  const other = recent(order === "full" ? "empty" : "full");
  const turned = other?.next === null ? { ...other, servers: [...other.servers].reverse() } : null;
  return recent(order) ?? turned;
}

interface Props {
  place: string;
  picked: string;
  userIds: number[];
  whoIn: (jobId: string) => string[];
  onPick: (jobId: string, placeId: number | null) => void;
  onJoin: (jobId: string, placeId: number | null) => void;
  onError: (error: unknown) => void;
  onClose: () => void;
}

export function ServersView(props: Props) {
  const { place, picked, userIds, whoIn, onPick, onJoin, onError, onClose } = props;
  const [order, setOrder] = useState("full");
  const [servers, setServers] = useState<Server[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [wait, setWait] = useState<{ left: number; cursor: string | null } | null>(null);
  const [username, setUsername] = useState("");
  const [looking, setLooking] = useState<Looking | null>(null);
  const [found, setFound] = useState<{ who: string; what: Found } | null>(null);
  const [menu, setMenu] = useState<{ at: Point; server: Server } | null>(null);
  const latest = useRef(0);
  const shown = useRef<Server[]>([]);

  const show = useCallback((list: Server[], cursor: string | null) => {
    shown.current = list;
    setServers(list);
    setNext(cursor);
  }, []);

  const load = useCallback(
    async (cursor: string | null) => {
      const turn = ++latest.current;
      setLoading(true);
      setProblem(null);
      try {
        const page = await loadServers(place, order === "full", cursor);
        if (turn !== latest.current) return;
        if (page.wait !== null) {
          setWait({ left: page.wait, cursor });
          return;
        }
        const old = cursor ? shown.current : [];
        const ids = new Set(old.map((server) => server.job_id));
        const list = [...old, ...page.servers.filter((server) => !ids.has(server.job_id))];
        show(list, page.next);
        const at = (cursor && kept.get(`${place} ${order}`)?.at) || Date.now();
        kept.set(`${place} ${order}`, { servers: list, next: page.next, at });
      } catch (error) {
        if (turn === latest.current) setProblem(String(error));
      } finally {
        if (turn === latest.current) setLoading(false);
      }
    },
    [place, order, show],
  );

  useEffect(() => {
    const recent = known(place, order);
    setWait(null);
    show(recent?.servers ?? [], recent?.next ?? null);
    if (recent) {
      setProblem(null);
      setLoading(false);
    } else void load(null);
    return () => void latest.current++;
  }, [place, order, load, show]);

  useEffect(() => {
    if (!wait) return;
    const timer = setTimeout(() => {
      if (wait.left > 1) return setWait({ ...wait, left: wait.left - 1 });
      setWait(null);
      void load(wait.cursor);
    }, 1000);
    return () => clearTimeout(timer);
  }, [wait, load]);

  useEffect(() => {
    const steps = onSearch((step) => setLooking((now) => now && step));
    return () => void steps.then((stop) => stop());
  }, []);

  useEffect(() => {
    setFound(null);
    return () => void stopSearch();
  }, [place]);

  const breaks = looking?.wait ?? null;
  useEffect(() => {
    if (breaks === null || breaks <= 1) return;
    const timer = setTimeout(
      () => setLooking((now) => now && { ...now, wait: breaks - 1 }),
      1000,
    );
    return () => clearTimeout(timer);
  }, [breaks]);

  const find = async (event: FormEvent) => {
    event.preventDefault();
    if (looking) return void stopSearch();
    const who = username.trim();
    if (!who) return;
    setProblem(null);
    setFound(null);
    setLooking({ looked: 0, wait: null });
    try {
      const what = await findPlayer(userIds, place, who);
      if (what.state !== "stopped") setFound({ who, what });
    } catch (error) {
      setProblem(String(error));
    } finally {
      setLooking(null);
    }
  };

  const row = (server: Server, names: string[], game: string | null, placeId: number | null) => (
    <li key={server.job_id} className={server.job_id === picked ? "picked" : undefined}>
      <button
        type="button"
        className="game server"
        title={server.job_id}
        onClick={() => onPick(server.job_id, placeId)}
        onContextMenu={(event) => {
          event.preventDefault();
          setMenu({ at: { x: event.clientX, y: event.clientY }, server });
        }}
      >
        <span>{server.most > 0 && `${server.playing} of ${server.most}`}</span>
        <span className="who">
          <i>{server.job_id}</i>
          <span>{[...names, game].filter(Boolean).join(", ")}</span>
        </span>
        <b>{server.ping !== null && `${Math.round(server.ping)} ms`}</b>
      </button>
    </li>
  );

  const here = found?.what.state === "here" ? found.what : null;
  const result = () => {
    if (!here || !found) return null;
    const full = servers.find((it) => it.job_id === here.server.job_id) ?? here.server;
    return row(full, [found.who], here.game, here.place_id);
  };
  const outcome = () => {
    if (looking) {
      const count = looking.looked > 0 ? `Looked through ${looking.looked} servers` : "Looking";
      return looking.wait === null
        ? count
        : `${count}, Roblox lets it go on in ${looking.wait} s`;
    }
    if (found?.what.state === "nowhere") {
      const seen = `${found.who} wasn't seen in ${found.what.looked} servers.`;
      return `${seen} Roblox only shows a few players of each.`;
    }
    if (found?.what.state === "hidden") {
      const hidden = "Roblox hides who's in these servers";
      return `${hidden}, so ${found.who} is only found if you can join them.`;
    }
    if (here && !here.sure) return "Found by avatar, someone else could have the same one.";
    return wait && `Roblox lets you load more in ${wait.left} s`;
  };
  const text = outcome();
  const nothing = problem ?? (!loading && !wait && "No open servers");
  const paused = loading || wait !== null;
  const target = menu && here?.server.job_id === menu.server.job_id ? here.place_id : null;
  const copy = (jobId: string, link: boolean) =>
    copyServer(target ? String(target) : place, jobId, link).catch(onError);

  return (
    <div className="pane" onKeyDown={(event) => event.key === "Escape" && onClose()}>
      <form className="finder" onSubmit={(event) => void find(event)}>
        <select
          autoFocus
          className="wide"
          value={order}
          aria-label="Order"
          onChange={(event) => setOrder(event.target.value)}
        >
          <option value="full">Most players</option>
          <option value="empty">Fewest players</option>
        </select>
        <button
          type="button"
          disabled={paused}
          onClick={() => {
            setFound(null);
            void load(null);
          }}
        >
          Refresh
        </button>
        <button type="button" onClick={onClose}>
          Back
        </button>
        <input
          value={username}
          placeholder="Find a player by username"
          aria-label="Find a player by username"
          spellCheck={false}
          onChange={(event) => {
            setUsername(event.target.value);
            setFound(null);
            setProblem(null);
          }}
        />
        <button type="submit" disabled={!looking && !username.trim()}>
          {looking ? "Stop" : "Find"}
        </button>
      </form>
      <ul className="games">
        {here
          ? result()
          : servers.map((server) => row(server, whoIn(server.job_id), null, null))}
        {!here && next && servers.length > 0 && (
          <li className="more">
            <button type="button" disabled={paused} onClick={() => void load(next)}>
              More
            </button>
          </li>
        )}
        {!here && servers.length === 0 && <li className="empty">{nothing}</li>}
      </ul>
      {problem && servers.length > 0 && <p className="failed">{problem}</p>}
      {text && (
        <p role="status" className="hint">
          {text}
        </p>
      )}
      {menu && (
        <ServerMenu
          at={menu.at}
          joining={userIds.length}
          onJoin={() => onJoin(menu.server.job_id, target)}
          onCopyId={() => void copy(menu.server.job_id, false)}
          onCopyLink={() => void copy(menu.server.job_id, true)}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}
