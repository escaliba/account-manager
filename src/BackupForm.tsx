import { type FormEvent, useState } from "react";
import { type Restored, restoreBackup, saveBackup } from "./api";
import { PasswordField } from "./PasswordField";

const SHORTEST = 8;

interface Props {
  file: string | null;
  onSaved: (count: number) => void;
  onRestored: (restored: Restored) => Promise<void>;
  onCancel: () => void;
}

export function BackupForm({ file, onSaved, onRestored, onCancel }: Props) {
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [shown, setShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const saving = file === null;
  const fits = password.length >= SHORTEST && password === again;
  const ready = saving ? fits : password !== "";
  const mismatch = saving && again !== "" && !password.startsWith(again);
  const short = saving && again !== "" && password === again && !fits;
  const wrong =
    problem ??
    (mismatch ? "The two don't match" : short ? "It needs 8 or more letters" : null);

  const type = (set: (text: string) => void) => (text: string) => {
    set(text);
    setProblem(null);
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!ready || busy) return;
    setBusy(true);
    try {
      if (saving) {
        const count = await saveBackup(password);
        if (count !== null) onSaved(count);
      } else await onRestored(await restoreBackup(password));
    } catch (error) {
      setProblem(String(error));
    } finally {
      setBusy(false);
    }
  };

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
      <PasswordField
        label={saving ? "Password for this file, 8 or more letters" : `Password of ${file}`}
        value={password}
        shown={shown}
        focus
        onChange={type(setPassword)}
        onShow={setShown}
      />
      {saving && (
        <PasswordField label="Again" value={again} shown={shown} onChange={type(setAgain)} />
      )}
      <p role="status" className={wrong ? "failed" : undefined}>
        {wrong ??
          (saving
            ? "Whoever has the file and this password can use your accounts."
            : "Adds what's missing. Accounts you already have stay as they are.")}
      </p>
      <div className="keys">
        <button type="button" onClick={onCancel}>
          Cancel
        </button>
        <button type="submit" className="main" disabled={!ready || busy}>
          {saving ? "Save file" : "Restore"}
        </button>
      </div>
    </form>
  );
}
