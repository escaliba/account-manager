import { type FormEvent, useState } from "react";
import { unlock } from "./api";

export function LockScreen({ onUnlocked }: { onUnlocked: () => Promise<void> }) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!password || busy) return;
    setBusy(true);
    try {
      await unlock(password);
      await onUnlocked();
    } catch (error) {
      setProblem(String(error));
      setPassword("");
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="locked" onSubmit={(event) => void submit(event)}>
      <input
        type="password"
        autoFocus
        value={password}
        placeholder="Password"
        aria-label="App password"
        autoComplete="off"
        onChange={(event) => {
          setPassword(event.target.value);
          setProblem(null);
        }}
      />
      <button type="submit" className="main" disabled={busy || !password}>
        Unlock
      </button>
      <p role="status" className="failed">
        {problem}
      </p>
    </form>
  );
}
