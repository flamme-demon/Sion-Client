import { beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => vi.fn());
const removeDatabase = vi.fn();
const stopPlayer = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: native }));
vi.mock("./lecteurActif", () => ({ definirLecteurActif: stopPlayer }));
import { purgerCachesApplication } from "./purgeCache";

beforeEach(() => {
  vi.clearAllMocks();
  native.mockResolvedValue(3);
  vi.stubGlobal("indexedDB", { deleteDatabase: removeDatabase });
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
});

it("attend la purge des deux caches natifs avant le cache de messages, en préservant la session et les préférences", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
  const wipePreferences = vi.spyOn(Storage.prototype, "clear");
  try {
    await purgerCachesApplication();
    expect(stopPlayer).toHaveBeenCalledWith(null);
    expect(native).toHaveBeenCalledWith("purger_caches_medias");
    expect(removeDatabase).toHaveBeenCalledExactlyOnceWith("sion-message-cache");
    expect(native.mock.invocationCallOrder[0]).toBeLessThan(removeDatabase.mock.invocationCallOrder[0]);
    expect(wipePreferences).not.toHaveBeenCalled();
  } finally { wipePreferences.mockRestore(); }
});

it("remonte un échec natif et ne prétend pas avoir tout nettoyé", async () => {
  Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
  native.mockRejectedValue(new Error("disque"));
  await expect(purgerCachesApplication()).rejects.toThrow("disque");
  expect(removeDatabase).not.toHaveBeenCalled();
});

it("nettoie le cache de messages hors Tauri sans appeler de commande native", async () => {
  await purgerCachesApplication();
  expect(native).not.toHaveBeenCalled();
  expect(removeDatabase).toHaveBeenCalledOnce();
});
