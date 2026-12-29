/**
 * Memes received on a phone: shown INSIDE Sion, and only when it is in the
 * foreground. Android would ask for the "display over other apps" permission,
 * intrusive and often refused. In the background, a meme is ignored.
 */
import { create } from "zustand";

export interface MemeAffiche {
  id: number;
  url: string;
  volume: number;
  emetteur: string | null;
  /**
   * Top left corner, in % of the screen (random position, as on the computer).
   */
  x: number;
  y: number;
}

interface MemePopState {
  memes: MemeAffiche[];
  montrer: (m: Omit<MemeAffiche, "id" | "x" | "y">) => void;
  retirer: (id: number) => void;
  vider: () => void;
}

let suivant = 1;

export const useMemePopStore = create<MemePopState>((set) => ({
  memes: [],
  montrer: (m) => {
    if (typeof document !== "undefined" && document.visibilityState !== "visible") return;
    const meme: MemeAffiche = { ...m, id: suivant++, x: 4 + Math.random() * 36, y: 8 + Math.random() * 42 };
    // Three on the screen at most: the oldest gives up its place.
    set((s) => ({ memes: [...s.memes.slice(-2), meme] }));
  },
  retirer: (id) => set((s) => ({ memes: s.memes.filter((m) => m.id !== id) })),
  vider: () => set({ memes: [] }),
}));

// Sion goes to the background: the memes on the screen leave.
if (typeof document !== "undefined") {
  document.addEventListener("visibilitychange", () => {
    if (document.visibilityState !== "visible") useMemePopStore.getState().vider();
  });
}
