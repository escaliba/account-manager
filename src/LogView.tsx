import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { copyLog, readLog } from "./api";
import { useLeave } from "./useLeave";

const READ_EVERY = 1000;
const MOST_LINES = 1000;
const NEAR_END = 24;
const PROBLEM = /failed|can't|couldn't|crashed|disconnected|signed out/i;

function Line({ text }: { text: string }) {
  const [, time, rest] = /^([\d:]{8}) {2}(.*)$/.exec(text) ?? ["", "", text];
  const request = /^(\d{3}) (.*?)( \(.*\))?$/.exec(rest);
  const answer = /^(API .*: )(\d{3})$/.exec(rest);
  const status = request?.[1] ?? answer?.[2];
  const code = status && <b className={status < "400" ? "good" : "bad"}>{status}</b>;
  return (
    <p>
      <time>{time}</time>
      {"  "}
      {request ? (
        <>
          {code} {request[2]}
          <i>{request[3]}</i>
        </>
      ) : answer ? (
        <>
          {answer[1]}
          {code}
        </>
      ) : (
        <span className={PROBLEM.test(rest) ? "bad" : undefined}>{rest}</span>
      )}
    </p>
  );
}

interface Props {
  onError: (error: unknown) => void;
  onClose: () => void;
}

export function LogView({ onError, onClose }: Props) {
  const [lines, setLines] = useState<{ id: number; text: string }[]>([]);
  const [copied, setCopied] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const atEnd = useRef(true);
  useLeave(onClose);

  useEffect(() => {
    let total = 0;
    let open = true;
    const read = async () => {
      const news = await readLog(total);
      if (!open || news.total === total) return;
      const first = news.total - news.lines.length;
      const fresh = news.lines.map((text, index) => ({ id: first + index, text }));
      total = news.total;
      setLines((now) => [...now, ...fresh].slice(-MOST_LINES));
    };
    read().catch(onError);
    const timer = setInterval(() => void read().catch(() => undefined), READ_EVERY);
    return () => {
      open = false;
      clearInterval(timer);
    };
  }, [onError]);

  useLayoutEffect(() => {
    if (atEnd.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [lines]);

  const copy = async () => {
    try {
      await copyLog();
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      onError(error);
    }
  };

  return (
    <div className="whole">
      <div className="actions">
        <p className="hint">Accounts show as the end of their user ID.</p>
        <button type="button" onClick={() => void copy()}>
          {copied ? "Copied" : "Copy"}
        </button>
        <button type="button" className="main" onClick={onClose}>
          Done
        </button>
      </div>
      <div
        ref={box}
        className="log"
        role="log"
        tabIndex={0}
        onScroll={({ currentTarget: it }) => {
          atEnd.current = it.scrollHeight - it.scrollTop - it.clientHeight < NEAR_END;
        }}
      >
        {lines.map(({ id, text }) => (
          <Line key={id} text={text} />
        ))}
      </div>
    </div>
  );
}
