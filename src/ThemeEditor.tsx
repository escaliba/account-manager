import { useEffect, useRef, useState } from "react";
import type { Theme } from "./api";
import { COLORS, FONTS, ROUNDEST, adjustsText } from "./theme";

interface Props {
  theme: Theme;
  isNew: boolean;
  onEdit: (part: Partial<Theme>) => void;
  onCancel: () => void;
  onDone: () => void;
}

function toColor(text: string): string | null {
  const digits = text.trim().replace(/^#/, "").toLowerCase();
  if (/^[0-9a-f]{6}$/.test(digits)) return `#${digits}`;
  if (/^[0-9a-f]{3}$/.test(digits)) return `#${digits.replace(/./g, "$&$&")}`;
  return null;
}

interface ColorProps {
  label: string;
  value: string;
  onChange: (color: string) => void;
}

function ColorField({ label, value, onChange }: ColorProps) {
  const [draft, setDraft] = useState<string | null>(null);
  const wrong = draft !== null && toColor(draft) === null;
  return (
    <div className="color">
      <label>
        <input type="color" value={value} onChange={(event) => onChange(event.target.value)} />
        {label}
      </label>
      <input
        className={wrong ? "missing" : undefined}
        value={draft ?? value}
        aria-label={`${label} as hex`}
        maxLength={9}
        spellCheck={false}
        onFocus={(event) => event.target.select()}
        onChange={(event) => {
          setDraft(event.target.value);
          const color = toColor(event.target.value);
          if (color && event.target.value.replace("#", "").trim().length === 6) onChange(color);
        }}
        onKeyDown={(event) => event.key === "Enter" && event.currentTarget.blur()}
        onBlur={() => {
          const color = draft === null ? null : toColor(draft);
          if (color && color !== value) onChange(color);
          setDraft(null);
        }}
      />
    </div>
  );
}

function Sample() {
  return (
    <div className="sample" aria-hidden inert>
      <div className="pane">
        <ul>
          <li role="option">
            <span className="who">Account</span>
            <span className="note">Dim text</span>
          </li>
          <li role="option" aria-selected>
            <span className="who">Selected</span>
            <span className="note">Dim text</span>
          </li>
          <li role="option">
            <span className="who">Another</span>
            <span className="note">
              <i className="failed">Problem</i>
            </span>
          </li>
        </ul>
      </div>
      <div>
        <input placeholder="Field" />
        <button type="button">Button</button>
        <button type="button" className="main">
          Join
        </button>
      </div>
    </div>
  );
}

export function ThemeEditor({ theme, isNew, onEdit, onCancel, onDone }: Props) {
  const done = useRef(onDone);
  done.current = onDone;
  useEffect(() => {
    const leave = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || document.querySelector("select:open")) return;
      event.stopPropagation();
      done.current();
    };
    addEventListener("keydown", leave, true);
    return () => removeEventListener("keydown", leave, true);
  }, []);

  return (
    <div className="editor">
      <div className="actions">
        <input
          value={theme.name}
          placeholder="Name"
          aria-label="Theme name"
          maxLength={40}
          spellCheck={false}
          autoFocus={isNew}
          onFocus={(event) => event.target.select()}
          onChange={(event) => onEdit({ name: event.target.value })}
        />
        <button type="button" title="Undo everything you changed here" onClick={onCancel}>
          Cancel
        </button>
        <button type="button" className="main" onClick={onDone}>
          Done
        </button>
      </div>
      <div className="halves">
        <div>
          {COLORS.map(([key, label]) => (
            <ColorField
              key={key}
              label={label}
              value={theme[key]}
              onChange={(color) => onEdit({ [key]: color })}
            />
          ))}
        </div>
        <div>
          <Sample />
          <div className="row wide">
            <label htmlFor="theme-font">Font</label>
            <select
              id="theme-font"
              value={theme.font in FONTS ? theme.font : "Segoe UI"}
              onChange={(event) => onEdit({ font: event.target.value })}
            >
              {Object.keys(FONTS).map((font) => (
                <option key={font} value={font}>
                  {font.replace("Microsoft", "MS")}
                </option>
              ))}
            </select>
          </div>
          <div className="row wide">
            <label htmlFor="theme-style">Style</label>
            <select
              id="theme-style"
              value={theme.classic ? "classic" : "flat"}
              onChange={(event) => onEdit({ classic: event.target.value === "classic" })}
            >
              <option value="flat">Flat</option>
              <option value="classic">Classic</option>
            </select>
          </div>
          <div className="row wide">
            <label htmlFor="theme-radius">
              Corners<i>{theme.radius === 0 ? "square" : `${theme.radius} px`}</i>
            </label>
            <input
              id="theme-radius"
              type="range"
              min={0}
              max={ROUNDEST}
              value={theme.radius}
              onChange={(event) => onEdit({ radius: Number(event.target.value) })}
            />
          </div>
          <div className="row">
            <label htmlFor="theme-boxed">Boxed sections</label>
            <input
              id="theme-boxed"
              type="checkbox"
              role="switch"
              checked={theme.boxed}
              onChange={(event) => onEdit({ boxed: event.target.checked })}
            />
          </div>
        </div>
      </div>
      {adjustsText(theme) && (
        <p className="hint">Some text is shown lighter or darker, so it stays readable.</p>
      )}
    </div>
  );
}
