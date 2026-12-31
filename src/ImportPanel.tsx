import { type DragEvent, type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import {
  type Account,
  type Brought,
  type Report,
  dropRam,
  importAccounts,
  onImport,
  pickRam,
  unlockRam,
} from "./api";
import { PasswordField } from "./PasswordField";

const RAM_FILE = /\.json(\.\w+)?$/i;

interface Props {
  open: boolean;
  hidden: boolean;
  locked: boolean;
  notice: ReactNode;
  onAdded: (accounts: Account[]) => Promise<void>;
  onBrought: (added: number, known: number) => Promise<void>;
  onUnlock: (then: () => Promise<void>) => void;
  onError: (error: unknown) => void;
  onClose: () => void;
}

function explain(failed: Report["failed"]): string[] {
  const lines = new Map<string, number[]>();
  failed.forEach(({ reason }, index) => {
    lines.set(reason, [...(lines.get(reason) ?? []), index + 1]);
  });
  return [...lines].map(
    ([reason, at]) => `${at.length > 1 ? "Lines" : "Line"} ${at.join(", ")}: ${reason}`,
  );
}

export function ImportPanel(props: Props) {
  const { open, hidden, locked, notice, onAdded, onBrought, onUnlock, onError, onClose } = props;
  const [text, setText] = useState("");
  const [reasons, setReasons] = useState<string[]>([]);
  const [progress, setProgress] = useState<[number, number] | null>(null);
  const [password, setPassword] = useState<string | null>(null);
  const [shown, setShown] = useState(false);
  const [reading, setReading] = useState(false);
  const field = useRef<HTMLTextAreaElement>(null);

  const asking = password !== null;
  const busy = progress !== null || reading;
  const lines = text.split(/\r?\n/);
  const count = lines.filter((line) => line.trim()).length;

  useEffect(() => {
    if (open) {
      field.current?.focus();
      return;
    }
    setText("");
    setReasons([]);
    setPassword(null);
    setShown(false);
  }, [open]);

  useEffect(() => {
    const steps = onImport((step) => setProgress((now) => now && step));
    return () => void steps.then((stop) => stop());
  }, []);

  const take = async (read: () => Promise<Brought | null>) => {
    setReading(true);
    setReasons([]);
    try {
      const brought = await read();
      if (brought?.state === "password") setPassword("");
      if (brought?.state === "done") {
        onClose();
        await onBrought(brought.added, brought.known);
      }
    } catch (error) {
      setReasons([String(error)]);
    } finally {
      setReading(false);
    }
  };

  const bring = async (read: () => Promise<Brought | null>) => {
    if (busy) return;
    if (locked) onUnlock(() => take(read));
    else await take(read);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (asking) {
      if (password) await bring(() => unlockRam(password));
      return;
    }
    if (count === 0 || busy) return;
    setProgress([0, count]);
    setReasons([]);
    try {
      const report = await importAccounts(text);
      setText(report.failed.map((failure) => lines[failure.line - 1]).join("\n"));
      setReasons(explain(report.failed));
      if (report.failed.length === 0) onClose();
      if (report.added.length > 0) await onAdded(report.added);
    } catch (error) {
      onError(error);
    } finally {
      setProgress(null);
    }
  };

  const drop = async (event: DragEvent) => {
    const files = [...event.dataTransfer.files];
    if (files.length === 0) return;
    event.preventDefault();
    const ram = files.find((file) => RAM_FILE.test(file.name));
    if (ram) {
      const bytes = new Uint8Array(await ram.arrayBuffer());
      await bring(() => dropRam([...bytes]));
      return;
    }
    const texts = await Promise.all(files.map((file) => file.text()));
    setText((now) => [now, ...texts].filter(Boolean).join("\n"));
  };

  return (
    <>
      <div className={open ? "drawer open" : "drawer"} inert={!open}>
        <form id="import" onSubmit={(event) => void submit(event)}>
          {asking ? (
            <div
              className="password"
              onKeyDown={(event) => event.key === "Escape" && !busy && onClose()}
            >
              <PasswordField
                label="Password of that file"
                value={password}
                shown={shown}
                focus
                onChange={(next) => {
                  setPassword(next);
                  setReasons([]);
                }}
                onShow={setShown}
              />
            </div>
          ) : (
            <div className={progress ? "sheet launching" : "sheet"}>
              <textarea
                ref={field}
                className={hidden ? "masked" : undefined}
                value={text}
                placeholder={"Cookies or user:pass, one per line"}
                aria-label="Cookies or user:pass, one per line"
                autoComplete="off"
                spellCheck={false}
                readOnly={busy}
                onChange={(event) => {
                  setText(event.target.value);
                  setReasons([]);
                }}
                onDrop={(event) => void drop(event)}
                onKeyDown={(event) => {
                  if (event.key === "Escape" && !busy) onClose();
                  if (event.key === "Enter" && event.ctrlKey) {
                    event.currentTarget.form?.requestSubmit();
                  }
                }}
              />
            </div>
          )}
          {reasons.map((reason) => (
            <p key={reason} className="failed">
              {reason}
            </p>
          ))}
        </form>
      </div>
      {open && (
        <div className="actions">
          {progress ? (
            <p className="step" role="status">
              Adding {Math.min(progress[0] + 1, progress[1])} of {progress[1]}
            </p>
          ) : (
            <>
              <button type="button" onClick={onClose}>
                Cancel
              </button>
              <button
                type="submit"
                form="import"
                disabled={busy || (asking ? !password : count === 0)}
              >
                {!asking && count > 1 ? `Add ${count}` : "Add"}
              </button>
              {notice}
              {!asking && (
                <button
                  type="button"
                  className="far"
                  title="AccountData.json of Roblox Account Manager or a fork"
                  disabled={busy}
                  onClick={() => void bring(pickRam)}
                >
                  From RAM
                </button>
              )}
            </>
          )}
        </div>
      )}
    </>
  );
}
