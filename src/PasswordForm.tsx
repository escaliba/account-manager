import { type FormEvent, useState } from "react";
import { setAppPassword } from "./api";
import { PasswordField } from "./PasswordField";

const SHORTEST = 8;

interface Props {
  mode: "set" | "change" | "remove";
  forGroup: string | null;
  onDone: () => Promise<void>;
  onCancel: () => void;
}

export function PasswordForm({ mode, forGroup, onDone, onCancel }: Props) {
  const [current, setCurrent] = useState("");
  const [next, setNext] = useState("");
  const [again, setAgain] = useState("");
  const [shown, setShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const removing = mode === "remove";
  const fits = removing || (next.length >= SHORTEST && next === again);
  const ready = fits && (mode === "set" || current !== "");
  const mismatch = again !== "" && !next.startsWith(again) ? "The two don't match" : null;
  const short = again !== "" && next === again && next.length < SHORTEST;
  const wrong = problem ?? mismatch ?? (short ? "It needs 8 or more letters" : null);

  const type = (set: (text: string) => void) => (text: string) => {
    set(text);
    setProblem(null);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    try {
      await setAppPassword(current, next, forGroup === null);
      await onDone();
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };

  const hint = removing
    ? "Everything that's locked opens up again."
    : `${forGroup === null ? "" : `Locks ${forGroup}. `}If you forget it, locked accounts can't be recovered.`;

  return (
    <form
      className="password"
      onSubmit={(event) => void submit(event)}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.stopPropagation();
        onCancel();
      }}
    >
      {mode !== "set" && (
        <PasswordField
          label="Current password"
          value={current}
          shown={shown}
          focus
          onChange={type(setCurrent)}
          onShow={setShown}
        />
      )}
      {!removing && (
        <>
          <PasswordField
            label={mode === "set" ? "Password, 8 or more letters" : "New password, 8 or more letters"}
            value={next}
            shown={shown}
            focus={mode === "set"}
            onChange={type(setNext)}
            onShow={mode === "set" ? setShown : undefined}
          />
          <PasswordField label="Again" value={again} shown={shown} onChange={type(setAgain)} />
        </>
      )}
      <p role="status" className={wrong ? "failed" : undefined}>
        {wrong ?? hint}
      </p>
      <div className="keys">
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className={removing ? "final" : "main"} disabled={!ready || busy}>
          {removing ? "Remove password" : "Save"}
        </button>
      </div>
    </form>
  );
}
