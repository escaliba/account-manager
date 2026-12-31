import { type CSSProperties, useState } from "react";
import { type Looks, type Theme, copyTheme, pasteTheme } from "./api";
import { COLORS, FONTS, PRESETS, ROUNDEST, chosenOf, shades } from "./theme";
import { useSure } from "./useSure";

interface Props {
  looks: Looks;
  onLooks: (looks: Looks, typing?: boolean) => void;
}

export function ThemesTab({ looks, onLooks }: Props) {
  const { sure, ask, forget, confirm } = useSure();
  const [note, setNote] = useState<{ text: string; failed: boolean } | null>(null);
  const theme = chosenOf(looks);
  const isOwn = !PRESETS.includes(theme);

  const choose = (next: Looks) => {
    setNote(null);
    forget();
    onLooks(next);
  };
  const add = (made: Theme) => {
    const id = crypto.randomUUID();
    choose({ ...looks, chosen: id, own: [...looks.own, { ...made, id }] });
  };
  const edit = (part: Partial<Theme>) => {
    const own = looks.own.map((it) => (it.id === theme.id ? { ...it, ...part } : it));
    onLooks({ ...looks, own }, true);
  };
  const attempt = async (work: () => Promise<string | null>) => {
    try {
      const text = await work();
      if (text) setNote({ text, failed: false });
    } catch (error) {
      setNote({ text: String(error), failed: true });
    }
  };

  return (
    <>
      <div className="cards" role="radiogroup" aria-label="Theme">
        {[...PRESETS, ...looks.own].map((it) => (
          <button
            key={it.id}
            type="button"
            role="radio"
            className="card"
            aria-checked={it.id === theme.id}
            onClick={() => choose({ ...looks, chosen: it.id })}
          >
            <span className="mini" style={shades(it) as CSSProperties} aria-hidden>
              <span>
                <s />
                <s />
                <s />
              </span>
              <span>
                <s />
                <s />
                <s />
              </span>
            </span>
            <span>{it.name}</span>
          </button>
        ))}
      </div>
      <div className="actions">
        {sure ? (
          <>
            <button type="button" onClick={forget}>
              Keep
            </button>
            <button
              type="button"
              className="final"
              onClick={() =>
                confirm(() =>
                  choose({
                    ...looks,
                    chosen: PRESETS[0].id,
                    own: looks.own.filter((it) => it.id !== theme.id),
                  }),
                )
              }
            >
              Remove
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              title="Make your own from this one"
              onClick={() => add({ ...theme, name: isOwn ? `${theme.name} copy` : "My theme" })}
            >
              {isOwn ? "Duplicate" : "Customize"}
            </button>
            <button
              type="button"
              title="From your clipboard, RAM themes work too"
              onClick={() =>
                void attempt(async () => {
                  add(await pasteTheme());
                  return null;
                })
              }
            >
              Import
            </button>
            <button
              type="button"
              title="To your clipboard"
              onClick={() =>
                void attempt(async () => {
                  await copyTheme(theme);
                  return `Copied ${theme.name}`;
                })
              }
            >
              Export
            </button>
            {isOwn && (
              <button type="button" onClick={ask}>
                Remove
              </button>
            )}
          </>
        )}
        <p role="status" className={note?.failed ? "failed" : undefined}>
          {note?.text}
        </p>
      </div>
      {isOwn && <Editor key={theme.id} theme={theme} onEdit={edit} />}
    </>
  );
}

function Editor({ theme, onEdit }: { theme: Theme; onEdit: (part: Partial<Theme>) => void }) {
  return (
    <div className="editor">
      <div className="swatches">
        {COLORS.map(([key, label]) => (
          <label key={key}>
            <input
              type="color"
              value={theme[key]}
              onChange={(event) => onEdit({ [key]: event.target.value })}
            />
            {label}
          </label>
        ))}
      </div>
      <div>
        <div className="row wide">
          <label htmlFor="theme-name">Name</label>
          <input
            id="theme-name"
            value={theme.name}
            maxLength={40}
            spellCheck={false}
            onChange={(event) => onEdit({ name: event.target.value })}
          />
        </div>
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
          <label htmlFor="theme-radius">Corners</label>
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
  );
}
