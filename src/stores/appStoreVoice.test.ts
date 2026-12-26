import { describe, it, expect, beforeAll, beforeEach } from "vitest";

// The store reads localStorage as soon as it is evaluated (downloaded files):
// without this stub first, the import alone fails in the node environment.
const store: Record<string, string> = {};
beforeAll(() => {
  Object.defineProperty(globalThis, "localStorage", {
    configurable: true,
    value: {
      getItem: (k: string) => store[k] ?? null,
      setItem: (k: string, v: string) => { store[k] = v; },
      removeItem: (k: string) => { delete store[k]; },
      clear: () => { for (const k of Object.keys(store)) delete store[k]; },
    },
  });
});

// eslint-disable-next-line @typescript-eslint/no-explicit-any
let useAppStore: any;
beforeAll(async () => {
  ({ useAppStore } = await import("./useAppStore"));
});

describe("disconnectVoice", () => {
  beforeEach(() => {
    useAppStore.setState({
      connectedVoiceChannel: "!salon:example.org",
      isMuted: true,
      isDeafened: true,
      e2eeUnhealthy: true,
    });
  });

  it("remet à zéro l'état vocal complet", () => {
    useAppStore.getState().disconnectVoice();
    const s = useAppStore.getState();
    expect(s.connectedVoiceChannel).toBeNull();
    expect(s.isMuted).toBe(false);
    expect(s.isDeafened).toBe(false);
    expect(s.e2eeUnhealthy).toBe(false);
  });
});
