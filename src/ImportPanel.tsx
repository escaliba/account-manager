import { type DragEvent, type FormEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Account, type Report, importAccounts, onImport } from "./api";

interface Props {
  open: boolean;
  hidden: boolean;
  notice: ReactNode;
  onAdded: (accounts: Account[]) => Promise<void>;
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

export function ImportPanel({ open, hidden, notice, onAdded, onError, onClose }: Props) {
  const [text, setText] = useState("");
  const [reasons, setReasons] = useState<string[]>([]);
  const [progress, setProgress] = useState<[number, number] | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);

  const busy = progress !== null;
  const lines = text.split(/\r?\n/);
  const count = lines.filter((line) => line.trim()).length;

  useEffect(() => {
    if (open) {
      field.current?.focus();
      return;
    }
    setText("");
    setReasons([]);
  }, [open]);

  useEffect(() => {
    const steps = onImport((step) => setProgress((now) => now && step));
    return () => void steps.then((stop) => stop());
  }, []);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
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
    const texts = await Promise.all(files.map((file) => file.text()));
    setText((now) => [now, ...texts].filter(Boolean).join("\n"));
  };

  return (
    <>
      <div className={open ? "drawer open" : "drawer"} inert={!open}>
        <form id="import" onSubmit={(event) => void submit(event)}>
          <div className={busy ? "sheet launching" : "sheet"}>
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
              <button type="submit" form="import" disabled={count === 0}>
                {count > 1 ? `Add ${count}` : "Add"}
              </button>
              {notice}
            </>
          )}
        </div>
      )}
    </>
  );
}
