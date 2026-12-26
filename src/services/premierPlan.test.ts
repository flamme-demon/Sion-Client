import { beforeEach, expect, it, vi } from "vitest";

let visibility: DocumentVisibilityState = "visible";

/** Fresh module: its state and listeners live at module level. */
async function load() {
  vi.resetModules();
  return import("./premierPlan");
}
const fire = (name: string) => window.dispatchEvent(new Event(name));

beforeEach(() => {
  visibility = "visible";
  Object.defineProperty(document, "visibilityState", { configurable: true, get: () => visibility });
});

it("after a loss of focus, only a gesture inside Sion brings the user back", async () => {
  const { utilisateurPresent } = await load();
  fire("blur");
  expect(utilisateurPresent()).toBe(false);
  fire("pointermove");
  fire("wheel");
  expect(utilisateurPresent()).toBe(false);
  fire("pointerdown");
  expect(utilisateurPresent()).toBe(true);
});

it("reading without touching the screen is not an absence, a hidden page is", async () => {
  vi.useFakeTimers();
  try {
    const { utilisateurPresent } = await load();
    vi.advanceTimersByTime(5 * 60_000);
    expect(utilisateurPresent()).toBe(true);
    visibility = "hidden";
    expect(utilisateurPresent()).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});
