import { create } from "zustand";
import { persist } from "zustand/middleware";
import { SION_DARK } from "../themes/builtin";
import type { Theme } from "../themes/types";
import { normaliserAccent } from "../themes/accent";

interface ThemeState {
  /** Active theme (id of a built-in or imported theme). */
  themeId: string;
  /** Imported themes (community JSON files). */
  customThemes: Theme[];
  /** Chosen accent colour (`#rrggbb`), or `null` for that of the theme. */
  accent: string | null;
  setThemeId: (id: string) => void;
  setAccent: (accent: string | null) => void;
  /**
   * Adds the imported one; same id = replacement (an update imported again).
   */
  upsertCustomTheme: (theme: Theme) => void;
  removeCustomTheme: (id: string) => void;
}

export const useThemeStore = create<ThemeState>()(
  persist(
    (set) => ({
      themeId: SION_DARK.id,
      customThemes: [],
      accent: null,
      setThemeId: (id) => set({ themeId: id }),
      // A value that is not a colour falls back to the accent of the theme.
      setAccent: (accent) => set({ accent: normaliserAccent(accent) }),
      upsertCustomTheme: (theme) =>
        set((s) => ({
          customThemes: [...s.customThemes.filter((t) => t.id !== theme.id), theme],
          themeId: theme.id,
        })),
      removeCustomTheme: (id) =>
        set((s) => ({
          customThemes: s.customThemes.filter((t) => t.id !== id),
          themeId: s.themeId === id ? SION_DARK.id : s.themeId,
        })),
    }),
    { name: "sion-theme", version: 1 },
  ),
);
