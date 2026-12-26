import { useEffect } from "react";
import { useLayoutStore } from "../stores/useLayoutStore";

/**
 * Shortcuts of the window: Ctrl+B folds the sidebar, Ctrl+Shift+P switches the
 * screen share between inline and floating. The text fields ignore them.
 *
 * The global shortcuts (mute the microphone or the output, play a sound outside
 * Sion) belong to the desktop client (GPUI); the APK has none.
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
