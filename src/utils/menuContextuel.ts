import type { CSSProperties, MouseEvent, TouchEvent } from "react";

/**
 * Context menu on a right click and on a long press (phone).
 *
 * On Android, the WebView does nothing useful with a long press on a line: it
 * selects its text, and the next touch only clears the selection. The long
 * press is therefore detected here (500 ms without moving), the text of the
 * line can no longer be selected, and lifting the finger does not count as a
 * touch.
 */
const DUREE_APPUI_MS = 500;
const TOLERANCE_PX = 10;

/**
 * Last menu opened by a long press: the `contextmenu` that the WebView
 * sometimes emits just after must not open it again, nor lifting the finger
 * count as a touch. Outside any line: a render may happen in between.
 */
let dernierAppuiLong = -Infinity;
const vientDUnAppuiLong = () => {
  const ecoule = performance.now() - dernierAppuiLong;
  return ecoule >= 0 && ecoule < 800;
};

export const EVENEMENT_FERMER_MENU = "sion-fermer-menu-contextuel";
/** Back closes the displayed menu before moving the mobile navigation. */
export function fermerMenuContextuel(): boolean {
  const event = new Event(EVENEMENT_FERMER_MENU, { cancelable: true });
  window.dispatchEvent(event);
  return event.defaultPrevented;
}

let minuteur: ReturnType<typeof setTimeout> | undefined;
let depart: { x: number; y: number } | null = null;

function annuler(): void {
  clearTimeout(minuteur);
  minuteur = undefined;
  depart = null;
}

/** Neither text selection nor the native menu of the WebView on the line. */
export const STYLE_SANS_SELECTION: CSSProperties = {
  userSelect: "none",
  WebkitUserSelect: "none",
  WebkitTouchCallout: "none",
};

export function gestesMenuContextuel(ouvrir: (x: number, y: number) => void) {
  return {
    onContextMenu: (e: MouseEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (vientDUnAppuiLong()) return;
      ouvrir(e.clientX, e.clientY);
    },
    onTouchStart: (e: TouchEvent) => {
      annuler();
      if (e.touches.length !== 1) return;
      const t = e.touches[0];
      depart = { x: t.clientX, y: t.clientY };
      minuteur = setTimeout(() => {
        const point = depart;
        annuler();
        if (!point) return;
        dernierAppuiLong = performance.now();
        navigator.vibrate?.(15);
        ouvrir(point.x, point.y);
      }, DUREE_APPUI_MS);
    },
    onTouchMove: (e: TouchEvent) => {
      const t = e.touches[0];
      if (depart && t && Math.hypot(t.clientX - depart.x, t.clientY - depart.y) > TOLERANCE_PX) annuler();
    },
    onTouchEnd: (e: TouchEvent) => {
      annuler();
      // Lifting the finger after a long press is not a touch: otherwise the
      // line (a direct message, for instance) would open under the menu.
      if (vientDUnAppuiLong()) e.preventDefault();
    },
    onTouchCancel: annuler,
  };
}

/**
 * Was the menu just opened by a long press? Lifting the finger may produce a
 * `mousedown` outside the menu, which would close it at once.
 */
export function ouvertALInstant(): boolean {
  return vientDUnAppuiLong();
}
