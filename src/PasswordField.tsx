import { useLayoutEffect, useRef } from "react";
import { Icon } from "./Icon";

interface Props {
  label: string;
  value: string;
  shown: boolean;
  focus?: boolean;
  onChange: (text: string) => void;
  onShow?: (shown: boolean) => void;
}

export function PasswordField({ label, value, shown, focus, onChange, onShow }: Props) {
  const field = useRef<HTMLInputElement>(null);

  // switching the type throws the cursor back to the start
  useLayoutEffect(() => {
    const input = field.current;
    if (input && input === document.activeElement) {
      input.setSelectionRange(input.value.length, input.value.length);
    }
  }, [shown]);

  return (
    <span className="starred">
      <input
        ref={field}
        type={shown ? "text" : "password"}
        autoFocus={focus}
        value={value}
        placeholder={label}
        aria-label={label}
        autoComplete="off"
        spellCheck={false}
        onChange={(event) => onChange(event.target.value)}
      />
      {onShow && (
        <button
          type="button"
          className="bare"
          aria-label={shown ? "Hide password" : "Show password"}
          title={shown ? "Hide" : "Show"}
          aria-pressed={shown}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onShow(!shown)}
        >
          <Icon name={shown ? "hidden" : "eye"} />
        </button>
      )}
    </span>
  );
}
