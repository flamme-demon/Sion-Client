import type { UpdateInfo } from "../services/updateService";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
const mocks = vi.hoisted(() => ({
  check: vi.fn(), invoke: vi.fn(), listen: vi.fn(), unlisten: vi.fn(), open: vi.fn(),
  installUpdate: vi.fn(), updateInstallState: vi.fn(),
  settings: { experimentalUpdates: false }, app: { connectedVoiceChannel: null as string | null },
}));
vi.mock("../services/updateService", () => ({ checkForUpdate: mocks.check }));
vi.mock("./useSettingsStore", () => ({ useSettingsStore: { getState: () => mocks.settings } }));
vi.mock("./useAppStore", () => ({ useAppStore: { getState: () => mocks.app } }));
vi.mock("../utils/openExternal", () => ({ openExternalUrl: mocks.open }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
const update: UpdateInfo = { tag: "v2.0.0-beta.8", version: "2.0.0-beta.8", channel: "beta", notes: "", releaseUrl: "https://example.com/release", integrated: true, downloadUrl: "https://example.com/Sion.exe" };

beforeEach(() => {
  vi.resetModules(); vi.clearAllMocks();
  mocks.settings.experimentalUpdates = true; mocks.app.connectedVoiceChannel = null;
  mocks.listen.mockResolvedValue(mocks.unlisten);
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: {}, configurable: true });
  // L'installation intégrée passe par le pont de l'APK.
  vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Linux; Android 15)");
  mocks.installUpdate.mockReturnValue("installing"); mocks.updateInstallState.mockReturnValue("installing");
  Object.defineProperty(window, "__SION__", {
    value: { installUpdate: mocks.installUpdate, updateInstallState: mocks.updateInstallState }, configurable: true,
  });
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
});
afterEach(() => {
  delete window.__TAURI_INTERNALS__;
  delete (window as { __SION__?: unknown }).__SION__;
  vi.useRealTimers(); vi.restoreAllMocks();
});
describe("update lifecycle", () => {
  it("stages a download without installing, then installs only on request", async () => {
    const { useUpdateStore: store } = await import("./useUpdateStore");
    mocks.check.mockResolvedValue(update); mocks.invoke.mockResolvedValue("/cache/package.bin");
    await store.getState().check(); await store.getState().download();
    expect(store.getState().status).toBe("ready");
    expect(mocks.invoke.mock.calls.map((call) => call[0])).toEqual(["update_download"]);
    expect(mocks.unlisten).toHaveBeenCalledOnce();
    await store.getState().install();
    expect(mocks.installUpdate).toHaveBeenCalledExactlyOnceWith("/cache/package.bin", update.version);
    expect(mocks.invoke).toHaveBeenCalledOnce();
  });
  it("installs on explicit request during a voice call", async () => {
    const { useUpdateStore: store } = await import("./useUpdateStore");
    store.setState({ update, stagedPath: "/cache/package.bin", status: "ready" });
    mocks.app.connectedVoiceChannel = "!call:example.com";
    await store.getState().install();
    expect(mocks.installUpdate).toHaveBeenCalledExactlyOnceWith("/cache/package.bin", update.version);
    expect(store.getState().status).toBe("installing");
  });
  it("clears an experimental package after opting out, even offline", async () => {
    const { useUpdateStore: store } = await import("./useUpdateStore");
    mocks.check.mockResolvedValue(update); await store.getState().check();
    store.setState({ stagedPath: "/cache/package.bin", status: "ready" });
    mocks.settings.experimentalUpdates = false; mocks.check.mockRejectedValue(new Error("offline"));
    await store.getState().check();
    expect(store.getState().update).toBeNull(); expect(store.getState().stagedPath).toBeNull();
  });
  it("keeps installation available for retry after an installer failure", async () => {
    const { useUpdateStore: store } = await import("./useUpdateStore");
    store.setState({ update, stagedPath: "/cache/package.bin", status: "ready" });
    mocks.installUpdate.mockReturnValueOnce("error:permission denied");
    await store.getState().install();
    expect(store.getState().status).toBe("error"); expect(store.getState().stagedPath).toBeTruthy();
    await store.getState().install();
    expect(mocks.installUpdate).toHaveBeenCalledTimes(2);
  });
  it("n'installe rien hors de l'APK : le bureau se met à jour par GPUI", async () => {
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (X11; Linux x86_64)");
    const { useUpdateStore: store } = await import("./useUpdateStore");
    store.setState({ update, stagedPath: "/cache/package.bin", status: "ready" });
    await store.getState().install();
    expect(store.getState().status).toBe("error");
    expect(mocks.installUpdate).not.toHaveBeenCalled(); expect(mocks.invoke).not.toHaveBeenCalled();
  });
  it("ignores a stale check after changing channel", async () => {
    const { useUpdateStore: store } = await import("./useUpdateStore");
    let resolve!: (value: unknown) => void;
    mocks.check.mockImplementationOnce(() => new Promise((r) => { resolve = r; })).mockResolvedValueOnce(null);
    const oldCheck = store.getState().check();
    mocks.settings.experimentalUpdates = false; await store.getState().check();
    resolve(update); await oldCheck;
    expect(store.getState().update).toBeNull();
  });
});
