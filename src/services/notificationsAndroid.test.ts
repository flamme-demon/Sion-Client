import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { matrice, reglages } = await vi.hoisted(async () => {
  const { createStore } = await import("zustand/vanilla");
  return {
    matrice: createStore<{ channels: { id: string; name: string; isDM?: boolean }[] }>(() => ({ channels: [] })),
    reglages: createStore(() => ({ notificationMode: "mentions" })),
  };
});
vi.mock("../stores/useMatrixStore", () => ({ useMatrixStore: matrice }));
vi.mock("../stores/useSettingsStore", () => ({ useSettingsStore: reglages }));

import { synchroniserNotificationsAndroid } from "./notificationsAndroid";

const pont = { saveRoomInfo: vi.fn(), setNotificationMode: vi.fn() };
let arreter: (() => void) | undefined;

beforeEach(() => {
  matrice.setState({ channels: [] });
  reglages.setState({ notificationMode: "mentions" });
  vi.clearAllMocks();
  vi.stubGlobal("window", { __SION__: pont });
});
afterEach(() => {
  arreter?.();
  arreter = undefined;
  vi.unstubAllGlobals();
});

describe("métadonnées des notifications Android", () => {
  it("transmet le MP arrivé après la connexion du moteur Rust", () => {
    arreter = synchroniserNotificationsAndroid();
    expect(pont.saveRoomInfo).not.toHaveBeenCalled();
    matrice.setState({ channels: [{ id: "!narkow:sionchat.fr", name: "narkow", isDM: true }] });
    expect(pont.saveRoomInfo).toHaveBeenCalledWith("!narkow:sionchat.fr", "narkow", true);
    expect(pont.setNotificationMode).toHaveBeenCalledWith("mentions");
  });

  it("transmet les salons déjà chargés et leurs changements sans réécrire les autres", () => {
    const salon = { id: "!salon:x", name: "Salon", isDM: false };
    matrice.setState({ channels: [salon] });
    arreter = synchroniserNotificationsAndroid();
    expect(pont.saveRoomInfo).toHaveBeenCalledWith(salon.id, "Salon", false);
    matrice.setState({ channels: [{ ...salon }] });
    expect(pont.saveRoomInfo).toHaveBeenCalledTimes(1);
    matrice.setState({ channels: [{ ...salon, name: "narkow", isDM: true }] });
    expect(pont.saveRoomInfo).toHaveBeenLastCalledWith(salon.id, "narkow", true);
  });

  it("applique un changement de mode sans devoir se reconnecter", () => {
    arreter = synchroniserNotificationsAndroid();
    reglages.setState({ notificationMode: "minimal" });
    expect(pont.setNotificationMode).toHaveBeenLastCalledWith("minimal");
  });

  it("arrête la transmission quand la session se termine", () => {
    const stop = synchroniserNotificationsAndroid();
    stop();
    matrice.setState({ channels: [{ id: "!autre:x", name: "Autre" }] });
    reglages.setState({ notificationMode: "all" });
    expect(pont.saveRoomInfo).not.toHaveBeenCalled();
    expect(pont.setNotificationMode).toHaveBeenCalledTimes(1);
  });
});
