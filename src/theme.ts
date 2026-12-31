import type { Looks, Theme } from "./api";

export const COLORS = [
  ["window", "Window"],
  ["list", "List"],
  ["fields", "Fields"],
  ["buttons", "Buttons"],
  ["text", "Text"],
  ["dim", "Dim text"],
  ["lines", "Lines"],
  ["accent", "Accent"],
] as const;

export const FONTS: Record<string, string> = {
  "Segoe UI": '"Segoe UI Variable Text", "Segoe UI", sans-serif',
  Tahoma: "Tahoma, sans-serif",
  "Microsoft Sans Serif": '"Microsoft Sans Serif", Tahoma, sans-serif',
  Consolas: "Consolas, monospace",
};

export const ROUNDEST = 12;

export const PRESETS: Theme[] = [
  {
    id: "default",
    name: "Default",
    window: "#0b0b0c",
    list: "#070708",
    fields: "#070708",
    buttons: "#101012",
    text: "#dcdce0",
    dim: "#9c9ca4",
    lines: "#1f1f20",
    accent: "#dcdce0",
    radius: 3,
    classic: false,
    boxed: false,
    font: "Segoe UI",
  },
  {
    id: "clumsy",
    name: "Clumsy",
    window: "#f0f0f0",
    list: "#ffffff",
    fields: "#ffffff",
    buttons: "#e4e4e4",
    text: "#000000",
    dim: "#5c5c5c",
    lines: "#bcbcbc",
    accent: "#0078d7",
    radius: 2,
    classic: true,
    boxed: true,
    font: "Tahoma",
  },
  {
    id: "ram",
    name: "RAM",
    window: "#292929",
    list: "#1e1f28",
    fields: "#3a3a3a",
    buttons: "#292929",
    text: "#ffffff",
    dim: "#b4b4b4",
    lines: "#454545",
    accent: "#0078d7",
    radius: 0,
    classic: true,
    boxed: false,
    font: "Microsoft Sans Serif",
  },
];

type Rgb = [number, number, number];
const BLACK = "#000000";
const WHITE = "#ffffff";

const rgb = (color: string) =>
  [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16)) as Rgb;

function mix(from: string, to: string, share: number): string {
  const end = rgb(to);
  const mixed = rgb(from).map((it, at) => Math.round(it + (end[at] - it) * share));
  return `#${mixed.map((it) => it.toString(16).padStart(2, "0")).join("")}`;
}

function light(color: string): number {
  const [red, green, blue] = rgb(color).map((it) => {
    const part = it / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
}

export function contrast(one: string, other: string): number {
  const [low, high] = [light(one), light(other)].sort((a, b) => a - b);
  return (high + 0.05) / (low + 0.05);
}

// Windows blue counts as dark, it has always had white text
const isDark = (color: string) => light(color) < 0.21;
const inkOn = (back: string) => (isDark(back) ? WHITE : BLACK);

function readable(color: string, back: string, least: number): string {
  for (let share = 0; share < 1; share += 0.1) {
    const next = mix(color, inkOn(back), share);
    if (contrast(next, back) >= least) return next;
  }
  return inkOn(back);
}

function inksOn(back: string, { text, dim }: Theme, name = "") {
  const dark = isDark(back);
  const ink = inkOn(back);
  const blends = isDark(text) === dark;
  return {
    [`--${name}text`]: readable(blends ? ink : text, back, 4.5),
    [`--${name}dim`]: readable(blends ? mix(ink, back, 0.2) : dim, back, 3.5),
    [`--${name}bright`]: ink,
    [`--${name}wash`]: ink,
    [`--${name}red-text`]: readable(dark ? "#f0858b" : "#b3212b", back, 3.5),
    [`--${name}red-lit`]: readable(dark ? "#ffa3a8" : "#8f1019", back, 4.5),
    [`--${name}green`]: readable(dark ? "#2fc272" : "#12813f", back, 3),
  };
}

const CLASSIC = ["face", "face-lit", "face-down", "bevel", "key-line", "key-line-lit"];
const FLAT_KEYS = Object.fromEntries(CLASSIC.map((name) => [`--${name}`, "initial"]));

function classicKeys(key: string): Record<string, string> {
  const dark = isDark(key);
  const [top, upper, lower, bottom] = dark
    ? [mix(key, WHITE, 0.07), mix(key, WHITE, 0.03), key, mix(key, BLACK, 0.1)]
    : [mix(key, WHITE, 0.5), mix(key, WHITE, 0.3), mix(key, BLACK, 0.03), mix(key, BLACK, 0.09)];
  const face = (by: string, share: number) => {
    const [a, b, c, d] = [top, upper, lower, bottom].map((it) => mix(it, by, share));
    return `linear-gradient(${a}, ${b} 50%, ${c} 50%, ${d})`;
  };
  return {
    "--face": face(key, 0),
    "--face-lit": face(WHITE, dark ? 0.08 : 0.4),
    "--face-down": face(BLACK, dark ? 0.25 : 0.1),
    "--bevel": `inset 0 0 0 1px rgb(255 255 255 / ${dark ? 9 : 65}%)`,
    "--key-line": mix(key, BLACK, dark ? 0.6 : 0.42),
    "--key-line-lit": dark ? mix(key, WHITE, 0.35) : mix(key, BLACK, 0.6),
  };
}

export function shades(theme: Theme): Record<string, string> {
  const { window, list, fields, buttons, text, dim, lines, accent, classic } = theme;
  const dark = isDark(window);
  const ink = inkOn(buttons);
  const [red, green, blue] = rgb(accent);
  const isColorful = Math.max(red, green, blue) - Math.min(red, green, blue) > 40;
  const picked = classic
    ? accent
    : isColorful
      ? mix(list, accent, 0.3)
      : mix(list, inkOn(list), 0.08);
  const accentText = contrast(WHITE, accent) >= 4 ? WHITE : "#0b0b0c";
  const pressed = classic ? buttons : mix(accent, inkOn(window), 0.3);
  return {
    "--ground": window,
    "--bar": dark ? mix(window, BLACK, 0.5) : window,
    "--list": list,
    "--field": fields,
    "--key": buttons,
    "--key-lit": mix(buttons, ink, 0.05),
    "--key-down": pressed,
    "--key-down-text": readable(classic ? text : accentText, pressed, 4.5),
    "--menu-lit": mix(buttons, ink, 0.08),
    "--line": lines,
    "--line-lit": mix(lines, text, 0.2),
    "--faint": readable(mix(dim, fields, 0.2), fields, 3),
    "--accent": accent,
    "--accent-lit": mix(accent, inkOn(window), 0.3),
    "--accent-text": accentText,
    "--mark": readable(accent, window, 3),
    "--picked": picked,
    "--idle": mix(dim, window, 0.55),
    "--shadow": `rgb(0 0 0 / ${dark ? 55 : 25}%)`,
    "--veil": `rgb(0 0 0 / ${dark ? 70 : 35}%)`,
    "--radius": `${theme.radius}px`,
    "--font": FONTS[theme.font] ?? FONTS["Segoe UI"],
    ...inksOn(window, theme),
    ...inksOn(list, theme, "list-"),
    ...inksOn(fields, theme, "field-"),
    ...inksOn(buttons, theme, "key-"),
    ...inksOn(picked, theme, "picked-"),
    ...(classic ? classicKeys(buttons) : FLAT_KEYS),
  };
}

export function adjustsText(theme: Theme): boolean {
  const all = shades(theme);
  return ["", "list-", "field-", "key-"].some(
    (name) => all[`--${name}text`] !== theme.text || all[`--${name}dim`] !== theme.dim,
  );
}

export const chosenOf = (looks: Looks) =>
  [...PRESETS, ...looks.own].find((it) => it.id === looks.chosen) ?? PRESETS[0];

export function wear(theme: Theme) {
  const root = document.documentElement;
  root.removeAttribute("style");
  root.toggleAttribute("data-classic", theme.classic);
  root.toggleAttribute("data-boxed", theme.boxed);
  if (theme.id === PRESETS[0].id) return;
  for (const [name, value] of Object.entries(shades(theme))) root.style.setProperty(name, value);
  root.style.colorScheme = isDark(theme.window) ? "dark" : "light";
}
