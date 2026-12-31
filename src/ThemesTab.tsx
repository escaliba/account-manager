import { type CSSProperties, useEffect, useRef, useState } from "react";
import { type Looks, type Theme, copyTheme, pasteTheme } from "./api";
import { type Point, ThemeMenu } from "./Menu";
import { DEFAULT, PRESETS, SIZES, TITLE, chosenOf, shades } from "./theme";
import { ThemeEditor } from "./ThemeEditor";
import { useSure } from "./useSure";

const MOST_THEMES = 50;
const LONGEST_TITLE = 40;

interface Props {
  looks: Looks;
  onLooks: (looks: Looks, typing?: boolean) => void;
}

const isBuiltIn = (theme: Theme) => PRESETS.includes(theme);

const isSame = (one: Theme, other: Theme) =>
  (Object.keys(one) as (keyof Theme)[]).every((key) => key === "id" || one[key] === other[key]);

function freeName(wanted: string, own: Theme[]): string {
  const taken = new Set([...PRESETS, ...own].map((it) => it.name.toLowerCase()));
  if (!taken.has(wanted.toLowerCase())) return wanted;
  const stem = wanted.replace(/ \d+$/, "").slice(0, 36);
  let next = 2;
  while (taken.has(`${stem} ${next}`.toLowerCase())) next++;
  return `${stem} ${next}`;
}

export function ThemesTab({ looks, onLooks }: Props) {
  const { sure, ask, forget, confirm } = useSure();
  const [doomed, setDoomed] = useState<Theme | null>(null);
  const [note, setNote] = useState<{ text: string; failed: boolean } | null>(null);
  const [menu, setMenu] = useState<{ at: Point; theme: Theme } | null>(null);
  const [before, setBefore] = useState<Looks | null>(null);
  const shelf = useRef<HTMLDivElement>(null);
  const theme = chosenOf(looks);

  useEffect(() => {
    if (before) return;
    shelf.current?.querySelector("[aria-pressed=true]")?.scrollIntoView({ block: "nearest" });
  }, [theme.id, before]);

  const choose = (next: Looks) => {
    setNote(null);
    forget();
    onLooks(next);
  };
  const add = (made: Theme): boolean => {
    if (looks.own.length >= MOST_THEMES) {
      setNote({ text: `${MOST_THEMES} themes is the most`, failed: true });
      return false;
    }
    const added = { ...made, id: crypto.randomUUID(), name: freeName(made.name, looks.own) };
    choose({ ...looks, chosen: added.id, own: [...looks.own, added] });
    return true;
  };
  const open = (it: Theme) => {
    choose({ ...looks, chosen: it.id });
    setBefore(looks);
  };
  const copy = (it: Theme) => {
    if (add({ ...it, name: isBuiltIn(it) ? `My ${it.name}` : it.name })) setBefore(looks);
  };
  const attempt = async (work: () => Promise<string>) => {
    forget();
    try {
      setNote({ text: await work(), failed: false });
    } catch (error) {
      setNote({ text: String(error), failed: true });
    }
  };
  const share = (it: Theme) =>
    void attempt(async () => {
      await copyTheme(it);
      return `Copied ${it.name}`;
    });
  const bring = () =>
    void attempt(async () => {
      const found = await pasteTheme();
      const known = [...PRESETS, ...looks.own].find((it) => isSame(it, found));
      if (known) {
        choose({ ...looks, chosen: known.id });
        return `You already have ${known.name}`;
      }
      if (!add(found)) throw `${MOST_THEMES} themes is the most`;
      return `Imported ${freeName(found.name, looks.own)}`;
    });
  const askAbout = (it: Theme) => {
    setNote(null);
    setDoomed(it);
    ask();
  };
  const remove = (it: Theme) => {
    const chosen = it.id === theme.id ? DEFAULT.id : looks.chosen;
    choose({ ...looks, chosen, own: looks.own.filter((other) => other.id !== it.id) });
    setNote({ text: `Removed ${it.name}`, failed: false });
  };

  if (before && !isBuiltIn(theme)) {
    return (
      <ThemeEditor
        key={theme.id}
        theme={theme}
        isNew={before.own.every((it) => it.id !== theme.id)}
        onEdit={(part) => {
          const own = looks.own.map((it) => (it.id === theme.id ? { ...it, ...part } : it));
          onLooks({ ...looks, own }, true);
        }}
        onCancel={() => {
          onLooks(before);
          setBefore(null);
        }}
        onDone={() => setBefore(null)}
      />
    );
  }

  const card = (it: Theme) => (
    <button
      key={it.id}
      type="button"
      className="card"
      title={it.name}
      aria-pressed={it.id === theme.id}
      onClick={() => choose({ ...looks, chosen: it.id })}
      onDoubleClick={() => !isBuiltIn(it) && open(it)}
      onContextMenu={(event) => {
        event.preventDefault();
        setMenu({ at: { x: event.clientX, y: event.clientY }, theme: it });
      }}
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
  );
  const key = (label: string, act: () => void, title?: string) => (
    <button type="button" title={title} onClick={act}>
      {label}
    </button>
  );

  return (
    <div className="themes">
      <div ref={shelf} className="shelf">
        <h4>Built in</h4>
        <div className="cards">{PRESETS.map(card)}</div>
        <h4>Yours</h4>
        {looks.own.length > 0 ? (
          <div className="cards">{looks.own.map(card)}</div>
        ) : (
          <p className="hint">None yet. Customize one, or import one you copied.</p>
        )}
      </div>
      <div className="actions">
        {sure && doomed ? (
          <>
            {key("Keep", forget)}
            <button
              type="button"
              className="final"
              onClick={() => confirm(() => remove(doomed))}
            >
              Remove
            </button>
            <p role="status" className="step">
              Remove {doomed.name}?
            </p>
          </>
        ) : (
          <>
            {isBuiltIn(theme)
              ? key("Customize", () => copy(theme), "Edit your own copy of it")
              : key("Edit", () => open(theme))}
            {!isBuiltIn(theme) && key("Duplicate", () => copy(theme))}
            {key("Export", () => share(theme), "Copy it to your clipboard")}
            {!isBuiltIn(theme) && key("Remove", () => askAbout(theme))}
            <p role="status" className={note?.failed ? "failed" : undefined}>
              {note?.text}
            </p>
            {key("Import", bring, "From your clipboard, RAM themes work too")}
          </>
        )}
      </div>
      <div className="always">
        <div className="row wide">
          <label htmlFor="text-size">Text size</label>
          <select
            id="text-size"
            className="long"
            value={looks.size}
            onChange={(event) => onLooks({ ...looks, size: Number(event.target.value) })}
          >
            {SIZES.map(([size, label]) => (
              <option key={size} value={size}>
                {label}
              </option>
            ))}
          </select>
        </div>
        <div className="row wide">
          <label htmlFor="app-title">Title</label>
          <input
            id="app-title"
            className="long"
            value={looks.title}
            placeholder={TITLE}
            maxLength={LONGEST_TITLE}
            spellCheck={false}
            onChange={(event) => onLooks({ ...looks, title: event.target.value }, true)}
          />
        </div>
      </div>
      {menu && (
        <ThemeMenu
          at={menu.at}
          own={!isBuiltIn(menu.theme)}
          onEdit={() => (isBuiltIn(menu.theme) ? copy(menu.theme) : open(menu.theme))}
          onDuplicate={() => copy(menu.theme)}
          onExport={() => share(menu.theme)}
          onRemove={() => askAbout(menu.theme)}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}
