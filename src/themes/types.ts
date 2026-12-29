/**
 * Theme system: shared definitions.
 *
 * The WHITELIST of the tokens applies everywhere: at runtime (`applyTheme` sets
 * each `--<name>` on `:root`), in the community exchange files (JSON
 * import/export) and in the validation. Adding a token = one line here + its
 * value in the built-in themes.
 */

/** Names of the tokens (the `--` prefix is added when applied). */
export const THEME_TOKEN_NAMES = [
  // Surfaces (M3)
  "color-surface",
  "color-surface-container-lowest",
  "color-surface-container-low",
  "color-surface-container",
  "color-surface-container-high",
  "color-surface-container-highest",
  "color-surface-variant",
  "color-inverse-surface",
  // On-surface + contours
  "color-on-surface",
  "color-on-surface-variant",
  "color-outline",
  "color-outline-variant",
  /** Thin separators (borders of areas, menus), independent of the text. */
  "color-border",
  // Primary
  "color-primary",
  "color-on-primary",
  "color-primary-container",
  "color-on-primary-container",
  // Secondary
  "color-secondary",
  "color-on-secondary",
  "color-secondary-container",
  "color-on-secondary-container",
  // Tertiary
  "color-tertiary",
  "color-on-tertiary",
  "color-tertiary-container",
  "color-on-tertiary-container",
  // Error
  "color-error",
  "color-on-error",
  "color-error-container",
  // Semantic
  "color-green",
  "color-red",
  "color-yellow",
  "color-orange",
  "color-accent",
  // Extended states
  "color-warning",
  "color-pending",
  "color-amber",
  "color-success",
  "color-success-hover",
  "color-glow-strong",
  "color-glow",
  // Typographie
  "font-family-sans",
  "font-family-mono",
] as const;

export type ThemeTokenName = (typeof THEME_TOKEN_NAMES)[number];

/**
 * Set of tokens, may be partial: merged over Sion Dark when applied, so that a
 * community theme can redefine only a few colours.
 */
export type ThemeTokens = Partial<Record<ThemeTokenName, string>>;

/** A theme, also the JSON exchange format (see themeService). */
export interface Theme {
  /** Unique identifier; the imported themes are prefixed with `custom-`. */
  id: string;
  name: string;
  /** Author, shown in the gallery for the imported themes. */
  author?: string;
  /** Version of the exchange format: refuse what cannot be read. */
  format: 1;
  /** Pilotera `color-scheme` quand Sion Light existera. */
  mode: "dark" | "light";
  tokens: ThemeTokens;
}
