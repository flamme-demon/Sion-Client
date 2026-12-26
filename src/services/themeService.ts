import { THEME_TOKEN_NAMES, type Theme, type ThemeTokenName, type ThemeTokens } from "../themes/types";
import { BUILTIN_THEMES, SION_DARK, SION_DARK_TOKENS } from "../themes/builtin";
import { useThemeStore } from "../stores/useThemeStore";
import { tokensAccent } from "../themes/accent";

/**
 * Merges the tokens of the theme over the base set (Sion Dark): a partial
 * community theme only needs to redefine what it changes. An accent colour,
 * when the user has chosen one, goes on top.
 */
export function resolveThemeTokens(theme: Theme, accent: string | null = null): Record<ThemeTokenName, string> {
  return { ...SION_DARK_TOKENS, ...theme.tokens, ...(accent ? tokensAccent(accent, theme.mode) : null) };
}

/**
 * Applies a theme: each token becomes an inline custom property on `:root`
 * (which wins over the compiled values of the Tailwind `@theme`), plus
 * `data-theme` and `color-scheme` (drives the native widgets: selects,
 * scrollbars).
 */
export function applyTheme(theme: Theme, accent: string | null = useThemeStore.getState().accent): void {
  const root = document.documentElement;
  const tokens = resolveThemeTokens(theme, accent);
  for (const name of THEME_TOKEN_NAMES) {
    root.style.setProperty(`--${name}`, tokens[name]);
  }
  root.dataset.theme = theme.id;
  root.style.colorScheme = theme.mode;
}

export function findTheme(id: string): Theme {
  const { customThemes } = useThemeStore.getState();
  return [...BUILTIN_THEMES, ...customThemes].find((t) => t.id === id) ?? SION_DARK;
}

export function getActiveTheme(): Theme {
  return findTheme(useThemeStore.getState().themeId);
}

/**
 * Previews a theme without choosing it, when its thumbnail is hovered in the
 * Settings. `null` restores the chosen theme. Nothing is saved: the next change
 * of the store applies the active theme anyway.
 *
 * `accent`: left out, the chosen one; `null`, none (preview of the "from the
 * theme" swatch); a colour, preview of that swatch.
 */
export function previewTheme(theme: Theme | null, accent?: string | null): void {
  applyTheme(theme ?? getActiveTheme(), accent === undefined ? useThemeStore.getState().accent : accent);
}

/**
 * Applies the current theme, then at each change of the store. To call at
 * startup, before the first React render (no flash of the default theme).
 */
export function installThemeSync(): void {
  applyTheme(getActiveTheme());
  useThemeStore.subscribe(() => applyTheme(getActiveTheme()));
}

/** Longest value of a token: safeguard for the imports. */
const MAX_VALUE_LEN = 200;

/**
 * Cleans the tokens of an imported theme. Only the names of the whitelist go
 * through; the values are limited and refuse `url()`, `;`, `{}` and `<>`
 * (declarations set with `setProperty` cannot escape, but this keeps the files
 * sound and without remote loading).
 */
export function sanitizeThemeTokens(raw: unknown): ThemeTokens {
  const out: ThemeTokens = {};
  if (!raw || typeof raw !== "object") return out;
  const whitelist = THEME_TOKEN_NAMES as readonly string[];
  for (const [key, value] of Object.entries(raw as Record<string, unknown>)) {
    if (!whitelist.includes(key)) continue;
    if (typeof value !== "string") continue;
    const trimmed = value.trim();
    if (!trimmed || trimmed.length > MAX_VALUE_LEN) continue;
    if (/[;{}<>]/.test(trimmed) || /url\s*\(/i.test(trimmed)) continue;
    out[key as ThemeTokenName] = trimmed;
  }
  return out;
}

/**
 * Parses and validates a theme file (JSON). Accepts partial themes (merged over
 * Sion Dark when applied), which makes community creation simple: copy-export,
 * change three colours, share.
 */
export function parseThemeFile(text: string): { theme: Theme } | { error: string } {
  let data: unknown;
  try {
    data = JSON.parse(text);
  } catch {
    return { error: "invalidJson" };
  }
  if (!data || typeof data !== "object" || Array.isArray(data)) {
    return { error: "invalidFormat" };
  }
  const d = data as Record<string, unknown>;
  const name = typeof d.name === "string" && d.name.trim() ? d.name.trim().slice(0, 60) : null;
  if (!name) return { error: "missingName" };
  if (typeof d.format === "number" && d.format > 1) return { error: "tooRecent" };
  const tokens = sanitizeThemeTokens(d.tokens);
  if (Object.keys(tokens).length === 0) return { error: "noTokens" };
  const mode: Theme["mode"] = d.mode === "light" ? "light" : "dark";
  const author =
    typeof d.author === "string" && d.author.trim() ? d.author.trim().slice(0, 40) : undefined;
  const rawId = typeof d.id === "string" && d.id.trim() ? d.id : name;
  const slug =
    rawId
      .toLowerCase()
      .replace(/^custom-/, "")
      .replace(/[^a-z0-9-]+/g, "-")
      .replace(/^-+|-+$/g, "")
      .slice(0, 40) || "theme";
  return {
    theme: { id: `custom-${slug}`, name, author, format: 1, mode, tokens },
  };
}

/**
 * Serialises a theme as standalone JSON (all the tokens resolved): the file to
 * share. The `custom-` prefix is removed from the id so that importing again
 * and sharing stay stable.
 */
export function themeToJson(theme: Theme): string {
  return JSON.stringify(
    {
      id: theme.id.replace(/^custom-/, ""),
      name: theme.name,
      author: theme.author,
      format: 1,
      mode: theme.mode,
      tokens: resolveThemeTokens(theme),
    },
    null,
    2,
  );
}
