/**
 * Preloading of the lazy screens (Settings, Admin), without which the first
 * click pays for loading the chunk.
 *
 * Two triggers, because one is not enough:
 * 1. `preloadHeavyScreens(delay)` after the sign-in: the startup stays light,
 *    the chunk leaves during an idle moment;
 * 2. `preloadHeavyScreens(0)` when hovering/pressing the button that opens the
 *    screen: a fast user pulls the chunk before even clicking.
 */
let started = false;

function loadHeavyScreens() {
  if (started) return;
  started = true;
  void import("../components/layout/SettingsPanel");
  void import("../components/layout/AdminPanel");
}

/** Starts the preloading (idempotent). `delayMs = 0`: at once. */
export function preloadHeavyScreens(delayMs = 300) {
  if (started) return;
  if (delayMs <= 0) loadHeavyScreens();
  else window.setTimeout(loadHeavyScreens, delayMs);
}
