import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "highlight.js/styles/github-dark.css";
import "./index.css";
import { openExternalUrl } from "./utils/openExternal";
import { hydrateSessionFromAppData, startSettingsMirror } from "./services/sessionPersist";
import { attachConsole, error as journalErreur } from "@tauri-apps/plugin-log";
import { installMemoryDiagnostics } from "./services/memoryDiagnostics";
import { initialiserDemarrage } from "./services/demarrage";
// Tracks "Sion in the foreground" from the start (system notifications).
import "./services/premierPlan";
// Phone: video of the shares hidden in the background and, if needed, on mobile
// data; must be installed before the first share arrives.
import "./stores/useVideoMasqueeStore";
// Phone: memes preloaded in memory when entering a voice room (Wi-Fi).
import "./services/memeCache";

initialiserDemarrage();

// Route Rust `log::*` records into the webview console — the only way to see
// them on the shipped Windows build (no terminal). Pairs with the Rust
// logger's Webview target. No-op outside Tauri.
attachConsole().catch(() => {});

// And the reverse: an uncaught JS error (React render included) goes to the
// Rust log, the only one readable without developer tools. Otherwise a blank
// page at startup would leave no trace.
window.addEventListener("error", (e) => {
  journalErreur(`[Sion][js] ${e.message} (${e.filename}:${e.lineno})\n${e.error?.stack ?? ""}`).catch(() => {});
});
window.addEventListener("unhandledrejection", (e) => {
  const raison = e.reason as { stack?: string } | undefined;
  journalErreur(`[Sion][js] promesse rejetée : ${raison?.stack ?? String(e.reason)}`).catch(() => {});
});

// DEV DIAGNOSTICS: memory counters (messages held, live blobs) in the
// console/log.
installMemoryDiagnostics();

// Intercept all clicks on external links to open in default browser (Tauri)
document.addEventListener("click", (e) => {
  // If a more specific handler has already cancelled the default action
  // (e.g. mention pills opening the user context menu), don't try to open
  // the link externally.
  if (e.defaultPrevented) return;

  const anchor = (e.target as HTMLElement).closest("a");
  if (!anchor) return;
  const href = anchor.getAttribute("href");
  if (!href) return;

  // Mention pills (matrix.to/#/@user:server) are handled in-app — never open
  // them externally even if no other handler called preventDefault.
  if (
    href.startsWith("https://matrix.to/#/@") ||
    href.startsWith("https://matrix.to/#/%40")
  ) {
    e.preventDefault();
    return;
  }

  // Only intercept external URLs (http/https), not internal anchors
  if (href.startsWith("http://") || href.startsWith("https://")) {
    e.preventDefault();
    openExternalUrl(href);
  }
});

// Block webview default keyboard shortcuts that open dialogs we don't
// want (Ctrl+S "Save page", Ctrl+P "Print", Ctrl+O "Open file", Ctrl+U "View
// source"). Keep Ctrl+R (reload) and Ctrl+F (find) alive — users genuinely
// expect those to work, and the real cause of spurious reloads was Vite
// watching .log files, not Ctrl+R.
window.addEventListener("keydown", (e) => {
  if (!(e.ctrlKey || e.metaKey)) return;
  const k = e.key.toLowerCase();
  if (k === "s" || k === "p" || k === "o" || k === "u") {
    e.preventDefault();
    e.stopPropagation();
  }
}, { capture: true });

// IMPORTANT: App, i18n and themeService are imported dynamically only AFTER the
// hydration. A static ES import is evaluated before this code: App would load
// the Zustand stores on an empty localStorage and keep the default values in
// memory, even if hydrateSessionFromAppData fills the storage a few
// milliseconds later. The first change would then overwrite the global backup
// (voiceSounds in particular).
async function bootstrap() {
  await hydrateSessionFromAppData();
  // Reloading the WebView does not unmount the React effects: free the players
  // of the old page before creating new ones.
  if (/Android/i.test(navigator.userAgent)) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("media_cache_liberer", { id: null }).catch(() => {});
  }

  // i18n reads sion-settings directly when the module is evaluated.
  await import("./i18n");
  // Pictures served by the Matrix core: see repriseImages.ts.
  (await import("./services/repriseImages")).installerRepriseImages();
  const [{ default: App }, { installThemeSync }, { useSettingsStore }] = await Promise.all([
    import("./App"),
    import("./services/themeService"),
    import("./stores/useSettingsStore"),
  ]);

  // Theme: applied before the first React render (no flash of the default
  // theme), but after its persistent store is restored.
  installThemeSync();

  // Language: as long as the user has not chosen one explicitly (empty
  // `language` store = "System"), the locale of the system is read from Rust,
  // since `navigator.language` may differ from it.
  if (!useSettingsStore.getState().language) {
    import("@tauri-apps/api/core").then(({ invoke }) =>
      invoke<string>("system_locale").then((loc) => {
        const lng = loc.slice(0, 2).toLowerCase();
        if (lng === "fr" || lng === "en") {
          import("i18next").then((i) => i.default.changeLanguage(lng)).catch(() => {});
        }
      }).catch(() => {}),
    ).catch(() => {});
  }
  // Keep the settings snapshot in app-data fresh as the user changes them.
  startSettingsMirror();
  // Volumes set per person: the voice engine only keeps them for the life of
  // the process.
  void import("./services/volumesParticipants").then((m) => m.appliquerTousLesVolumes()).catch(() => {});
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}

void bootstrap();
