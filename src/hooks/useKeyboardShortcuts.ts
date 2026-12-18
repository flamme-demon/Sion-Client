import { useEffect } from "react";
import { useLayoutStore } from "../stores/useLayoutStore";

/**
 * Raccourcis de la fenêtre : Ctrl+B replie la barre latérale, Ctrl+Maj+P
 * bascule le partage d'écran entre intégré et flottant. Les champs de saisie
 * les ignorent.
 *
 * Les raccourcis globaux (couper le micro, la sortie, jouer un son hors de
 * Sion) appartiennent au client bureau (GPUI) ; l'APK n'en a pas.
 */
export function useKeyboardShortcuts() {
  useEffect(() => {
    function handleLayoutKeyDown(e: KeyboardEvent) {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.repeat) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || target?.isContentEditable) return;
      if (!e.shiftKey && e.code === "KeyB") {
        e.preventDefault();
        useLayoutStore.getState().toggleSidebar();
        return;
      }
      if (e.shiftKey && e.code === "KeyP") {
        e.preventDefault();
        window.dispatchEvent(new Event("sion-toggle-video-meeting"));
      }
    }
    window.addEventListener("keydown", handleLayoutKeyDown);
    return () => window.removeEventListener("keydown", handleLayoutKeyDown);
  }, []);
}
