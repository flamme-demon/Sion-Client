/**
 * One presence model for read receipts and system notifications, initialized
 * at startup in main.tsx. Absence means the page is hidden (app in the
 * background, screen off) or has lost the focus. Reading a long message without
 * touching the screen is not an absence.
 */

/** Gestures that bring the user back after a loss of focus. */
const RETURN_EVENTS = ["pointerdown", "keydown", "touchstart", "focus"] as const;

/** Window events after which presence must be evaluated again. */
export const PRESENCE_EVENTS = [...RETURN_EVENTS, "blur"] as const;

let fenetreQuittee = false;

if (typeof window !== "undefined") {
  window.addEventListener("blur", () => { fenetreQuittee = true; });
  for (const e of RETURN_EVENTS) {
    window.addEventListener(e, () => { fenetreQuittee = false; }, { passive: true });
  }
}

export interface EtatPresence {
  present: boolean;
  visible: boolean;
  quittee: boolean;
}

export function etatPresence(): EtatPresence {
  const visible = document.visibilityState === "visible";
  return { present: visible && !fenetreQuittee, visible, quittee: fenetreQuittee };
}

/** Someone is looking at Sion: no notification needed, and what arrives is read. */
export function utilisateurPresent(): boolean {
  return etatPresence().present;
}
