/**
 * Custom accent colour.
 *
 * A colour chosen by the user is turned into readable shades by the Google
 * library behind "Material You": same perceptual colour space (HCT), same
 * "tonal spot" scheme.
 *
 * The accent ONLY touches the primary / secondary / tertiary families and
 * `accent`: buttons, links, selection, active tabs. The surfaces stay those of
 * the theme (Dark, Light and AMOLED keep their character) and the state colours
 * (error, speaking green…) do not move.
 */
import { argbFromHex, hexFromArgb, Hct, SchemeTonalSpot } from "@material/material-color-utilities";
import type { ThemeTokenName } from "./types";

/** Offered swatches; `null` = the accent of the theme itself. */
export const ACCENTS_PROPOSES: { id: string; hex: string }[] = [
  { id: "green", hex: "#3a9d4a" },
  { id: "teal", hex: "#00897b" },
  { id: "purple", hex: "#7e57c2" },
  { id: "pink", hex: "#d81b60" },
  { id: "orange", hex: "#f57c00" },
  { id: "red", hex: "#e53935" },
  { id: "yellow", hex: "#fbc02d" },
];

/** Tokens that the accent redefines. */
export const TOKENS_ACCENT = [
  "color-primary",
  "color-on-primary",
  "color-primary-container",
  "color-on-primary-container",
  "color-secondary",
  "color-on-secondary",
  "color-secondary-container",
  "color-on-secondary-container",
  "color-tertiary",
  "color-on-tertiary",
  "color-tertiary-container",
  "color-on-tertiary-container",
  "color-accent",
] as const satisfies readonly ThemeTokenName[];

type TokensAccent = Record<(typeof TOKENS_ACCENT)[number], string>;

/** `#rrggbb` in lower case, or `null` when the value is not one. */
export function normaliserAccent(valeur: unknown): string | null {
  if (typeof valeur !== "string") return null;
  const v = valeur.trim().toLowerCase();
  return /^#[0-9a-f]{6}$/.test(v) ? v : null;
}

const cache = new Map<string, TokensAccent>();

/** The accent tokens derived from a colour, for a light or dark theme. */
export function tokensAccent(hex: string, mode: "dark" | "light"): TokensAccent | null {
  const source = normaliserAccent(hex);
  if (!source) return null;
  const cle = `${source}/${mode}`;
  const connu = cache.get(cle);
  if (connu) return connu;
  const s = new SchemeTonalSpot(Hct.fromInt(argbFromHex(source)), mode === "dark", 0);
  const h = (argb: number) => hexFromArgb(argb);
  const tokens: TokensAccent = {
    "color-primary": h(s.primary),
    "color-on-primary": h(s.onPrimary),
    "color-primary-container": h(s.primaryContainer),
    "color-on-primary-container": h(s.onPrimaryContainer),
    "color-secondary": h(s.secondary),
    "color-on-secondary": h(s.onSecondary),
    "color-secondary-container": h(s.secondaryContainer),
    "color-on-secondary-container": h(s.onSecondaryContainer),
    "color-tertiary": h(s.tertiary),
    "color-on-tertiary": h(s.onTertiary),
    "color-tertiary-container": h(s.tertiaryContainer),
    "color-on-tertiary-container": h(s.onTertiaryContainer),
    "color-accent": h(s.primary),
  };
  // Dragging in a colour picker makes dozens of hues: the cache only keeps the
  // last ones.
  if (cache.size >= 32) cache.clear();
  cache.set(cle, tokens);
  return tokens;
}
