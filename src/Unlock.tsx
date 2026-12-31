import { type FormEvent, useEffect, useRef, useState } from "react";
import { unlock, unlockWithHello } from "./api";
import { Icon } from "./Icon";
import { PasswordField } from "./PasswordField";

const WINDOW_FIRST = 300;

interface Props {
  pin: boolean;
  askPin: boolean;
  onUnlocked: () => Promise<void>;
}

export function Unlock({ pin, askPin, onUnlocked }: Props) {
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
    <form className="unlock" onSubmit={submit}>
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
            Use Windows PIN
          </button>
        )}
      </div>
      <p role="status" className="failed">
        {problem}
      </p>
    </form>
  );
}

interface DialogProps {
  title: string;
  pin: boolean;
  onUnlocked: () => Promise<void>;
  onClose: () => void;
}

export function UnlockDialog({ title, pin, onUnlocked, onClose }: DialogProps) {
  useEffect(() => {
    const close = (event: KeyboardEvent) => event.key === "Escape" && onClose();
    addEventListener("keydown", close);
    return () => removeEventListener("keydown", close);
  }, [onClose]);

  return (
    <div
      className="veil"
      onMouseDown={(event) => event.target === event.currentTarget && onClose()}
    >
      <div className="dialog" role="dialog" aria-modal aria-label={title}>
        <header>
          <Icon name="lock" />
          <h2>{title}</h2>
          <button type="button" className="bare" aria-label="Cancel" title="Cancel" onClick={onClose}>
            <Icon name="close" />
          </button>
        </header>
        <Unlock pin={pin} askPin onUnlocked={onUnlocked} />
      </div>
    </div>
  );
}
