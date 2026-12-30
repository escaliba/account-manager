import { useCallback, useEffect, useRef, useState } from "react";
import { type Server, loadServers } from "./api";

interface Props {
  place: string;
  picked: string;
  whoIn: (jobId: string) => string[];
  onPick: (jobId: string) => void;
  onClose: () => void;
}

export function ServersView({ place, picked, whoIn, onPick, onClose }: Props) {
  const [order, setOrder] = useState("full");
  const [servers, setServers] = useState<Server[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const latest = useRef(0);

  const load = useCallback(
    async (cursor: string | null) => {
      const turn = ++latest.current;
      setLoading(true);
      setProblem(null);
      try {
        const page = await loadServers(place, order === "full", cursor);
        if (turn !== latest.current) return;
        setServers((now) => {
          const known = new Set(cursor ? now.map((server) => server.job_id) : []);
          const fresh = page.servers.filter((server) => !known.has(server.job_id));
          return cursor ? [...now, ...fresh] : fresh;
        });
        setNext(page.next);
      } catch (error) {
        if (turn === latest.current) setProblem(String(error));
      } finally {
        if (turn === latest.current) setLoading(false);
      }
    },
    [place, order],
  );

  useEffect(() => {
    void load(null);
    return () => void latest.current++;
  }, [load]);

  const nothing = problem ?? (!loading && "No open servers");

  return (
    <div className="pane" onKeyDown={(event) => event.key === "Escape" && onClose()}>
      <div className="tools">
        <select
          autoFocus
          className="wide"
          value={order}
          aria-label="Order"
          onChange={(event) => {
            setServers([]);
            setOrder(event.target.value);
          }}
        >
          <option value="full">Most players</option>
          <option value="empty">Fewest players</option>
        </select>
        <button type="button" disabled={loading} onClick={() => void load(null)}>
          Refresh
        </button>
        <button type="button" onClick={onClose}>
          Back
        </button>
      </div>
      <ul className="games">
        {servers.map((server) => {
          const own = whoIn(server.job_id);
          return (
            <li key={server.job_id} className={server.job_id === picked ? "picked" : undefined}>
              <button
                type="button"
                className="game server"
                title={server.job_id}
                onClick={() => onPick(server.job_id)}
              >
                <span>
                  {server.playing} of {server.most}
                </span>
                <span className="who">
                  <i>{server.job_id.slice(0, 8)}</i>
                  {own.join(", ")}
                </span>
                <b>{server.ping !== null && `${Math.round(server.ping)} ms`}</b>
              </button>
            </li>
          );
        })}
        {next && servers.length > 0 && (
          <li className="more">
            <button type="button" disabled={loading} onClick={() => void load(next)}>
              More
            </button>
          </li>
        )}
        {servers.length === 0 && <li className="empty">{nothing}</li>}
      </ul>
      {problem && servers.length > 0 && <p className="failed">{problem}</p>}
    </div>
  );
}
