import { type FormEvent, useEffect, useRef, useState } from "react";
import { unlock, unlockWithHello } from "./api";
import { PasswordField } from "./PasswordField";
import logo from "./logo.png";

const WINDOW_FIRST = 300;

interface Props {
  wholeApp?: boolean;
  pin: boolean;
  askPin: boolean;
  onUnlocked: () => Promise<void> | void;
  onCancel?: () => void;
}

export function Unlock({ wholeApp, pin, askPin, onUnlocked, onCancel }: Props) {
  const [password, setPassword] = useState("");
  const [shown, setShown] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const attempt = async (open: () => Promise<boolean>) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    try {
      if (await open()) await onUnlocked();
    } catch (error) {
      setProblem(String(error));
      setPassword("");
    } finally {
      setBusy(false);
    }
  };

  const latest = useRef(attempt);
  latest.current = attempt;
  const asksPin = useRef(pin && askPin);
  useEffect(() => {
    if (!asksPin.current) return;
    const timer = setTimeout(() => void latest.current(unlockWithHello), WINDOW_FIRST);
    return () => clearTimeout(timer);
  }, []);

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (password) void attempt(() => unlock(password).then(() => true));
  };

  return (
    <form
      className={wholeApp ? "locked" : "unlock"}
      onSubmit={submit}
      onKeyDown={(event) => {
        event.stopPropagation();
        if (event.key === "Escape") onCancel?.();
      }}
    >
      {wholeApp && <img src={logo} alt="" draggable={false} />}
      <div className="tools">
        <PasswordField
          label="App password"
          value={password}
          shown={shown}
          focus
          onChange={(text) => {
            setPassword(text);
            setProblem(null);
          }}
          onShow={setShown}
        />
        <button type="submit" className="main" disabled={busy || !password}>
          Unlock
        </button>
        {pin && (
          <button
            type="button"
            title="Windows PIN, face or fingerprint"
            disabled={busy}
            onClick={() => void attempt(unlockWithHello)}
          >
            {wholeApp ? "Use Windows PIN" : "PIN"}
          </button>
        )}
      </div>
      <p role="status" className="failed">
        {problem}
      </p>
    </form>
  );
}
