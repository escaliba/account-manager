import { useEffect, useRef, useState } from "react";
import type { Avatars, Client } from "./api";
import { Icon } from "./Icon";

const HOLD = 3000;
const TICK = 15000;

function age(since: number, now: number): string {
  const minutes = Math.max(0, Math.floor((now - since) / 60000));
  if (minutes < 60) return `${minutes}m`;
  return `${Math.floor(minutes / 60)}h ${String(minutes % 60).padStart(2, "0")}m`;
}

function HoldButton({ label, onDone }: { label: string; onDone: () => void }) {
  const [held, setHeld] = useState(false);
  const timer = useRef(0);
  const done = useRef(onDone);
  done.current = onDone;

  const stop = () => {
    clearTimeout(timer.current);
    setHeld(false);
  };
  const start = () => {
    stop();
    setHeld(true);
    timer.current = window.setTimeout(() => {
      setHeld(false);
      done.current();
    }, HOLD);
  };
  useEffect(() => () => clearTimeout(timer.current), []);

  return (
    <button
      type="button"
      className={held ? "hold held" : "hold"}
      style={{ "--hold": `${HOLD}ms` } as React.CSSProperties}
      onPointerDown={(event) => event.button === 0 && start()}
      onPointerUp={stop}
      onPointerLeave={stop}
      onPointerCancel={stop}
      onBlur={stop}
      onKeyDown={(event) => {
        if ((event.key === "Enter" || event.key === " ") && !event.repeat) start();
      }}
      onKeyUp={stop}
    >
      <span>{held ? "Keep holding" : label}</span>
    </button>
  );
}

interface Props {
  clients: Client[];
  avatars: Avatars;
  labelOf: (userId: number | null) => string;
  onArrange: () => void;
  onMinimize: () => void;
  onTerminate: (processIds: number[]) => void;
}

export function Clients(props: Props) {
  const { clients, avatars, labelOf, onArrange, onMinimize, onTerminate } = props;
  const [open, setOpen] = useState(false);
  const [now, setNow] = useState(Date.now);
  const box = useRef<HTMLDivElement>(null);
  const none = clients.length === 0;
  const act = (what: () => void) => {
    setOpen(false);
    what();
  };

  useEffect(() => {
    if (none) setOpen(false);
  }, [none]);

  useEffect(() => {
    if (!open) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), TICK);
    const outside = (event: Event) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      setOpen(false);
    };
    addEventListener("pointerdown", outside, true);
    addEventListener("keydown", escape, true);
    return () => {
      clearInterval(timer);
      removeEventListener("pointerdown", outside, true);
      removeEventListener("keydown", escape, true);
    };
  }, [open]);

  return (
    <div ref={box} className="clients">
      <button
        type="button"
        className="count"
        aria-expanded={open}
        disabled={none}
        onClick={() => setOpen(!open)}
      >
        {clients.length} open
        {!none && <Icon name="chevron" />}
      </button>
      {open && (
        <div className="popup" role="dialog" aria-label="Open Roblox windows">
          <div className="windows">
            {clients.map(({ process_id, user_id, since }) => {
              const label = labelOf(user_id);
              const picture = user_id === null ? undefined : avatars[user_id];
              return (
                <div key={process_id}>
                  <span className="face">
                    {picture ? <img src={picture} alt="" /> : label.charAt(0).toUpperCase()}
                  </span>
                  <span className="who">{label}</span>
                  <b>{age(since, now)}</b>
                  <button
                    type="button"
                    className="bare"
                    aria-label={`Terminate ${label}`}
                    title="Terminate"
                    onClick={() => onTerminate([process_id])}
                  >
                    <Icon name="close" />
                  </button>
                </div>
              );
            })}
          </div>
          <div className="both">
            <button
              type="button"
              title="Side by side, on the screen this window is on"
              onClick={() => act(onArrange)}
            >
              Arrange
            </button>
            <button
              type="button"
              title="As small as they get, then minimized"
              onClick={() => act(onMinimize)}
            >
              Minimize
            </button>
          </div>
          <HoldButton
            label="Hold to terminate all"
            onDone={() => onTerminate(clients.map((client) => client.process_id))}
          />
        </div>
      )}
    </div>
  );
}
