import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import type { SionMemberVersion } from "../../services/matrixService";

const niveaux = vi.hoisted(() => ({ moi: {} as Record<string, number>, elle: {} as Record<string, number> }));
const serveur = vi.hoisted(() => ({
  versions: [] as SionMemberVersion[],
  lire: vi.fn(),
  kickUser: vi.fn(async () => {}),
  banUser: vi.fn(async () => {}),
  setUserPowerLevel: vi.fn(async () => {}),
  createOrGetDMRoom: vi.fn(async () => "!mp"),
  sendPoke: vi.fn(async () => {}),
}));
const core = vi.hoisted(() => ({
  banniere: vi.fn(async (): Promise<string | null> => "sion-media://banniere"),
  salonsEnCommun: vi.fn(async () => ["!salon", "!mp"]),
  envoyerEvenement: vi.fn(async () => {}),
  ignorer: vi.fn(async () => {}),
  nePlusIgnorer: vi.fn(async () => {}),
  ignores: vi.fn(async () => []),
}));
const admin = vi.hoisted(() => ({ checkUserSuspended: vi.fn(async () => ({ suspended: false })), suspendUser: vi.fn(async () => {}) }));
vi.mock("../../i18n", () => import("../../test/traductions"));
vi.mock("../../services/moteur", () => ({ moteurRust: () => true }));
vi.mock("../../services/matrixCore", () => core);
vi.mock("../../services/adminService", () => admin);
vi.mock("../layout/panneaux", () => ({ fermerFeuilleMobile: () => false }));
vi.mock("../../services/matrixService", () => ({
  ...serveur,
  getUserPowerLevel: (s: string) => niveaux.moi[s] ?? 0,
  getMemberPowerLevel: (s: string) => niveaux.elle[s] ?? 0,
  getMatrixClient: () => null,
  getRoomMembers: () => [],
  getRoomClientVersions: (salon: string) => { serveur.lire(salon); return serveur.versions; },
}));

import { montage } from "../../test/interface";
import "../../test/traductions";
import { EVENEMENT_FERMER_MENU } from "../../utils/menuContextuel";
import { useAdminStore } from "../../stores/useAdminStore";
import { useAppStore } from "../../stores/useAppStore";
import { useAuthStore } from "../../stores/useAuthStore";
import { useLiveKitStore } from "../../stores/useLiveKitStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useSettingsStore } from "../../stores/useSettingsStore";
import { UserContextMenu } from "./UserContextMenu";

const vue = montage();
const fermer = vi.fn();
const salon = (id: string, plus = {}) => ({ id, name: id.slice(1), hasVoice: false, voiceUsers: [], isDM: false, ...plus });
const carte = () => document.querySelector(".sion-membre-feuille")!;
const bouton = (nom: string) => [...carte().querySelectorAll("button")].find((b) => b.textContent === nom || b.getAttribute("aria-label") === nom || b.textContent?.startsWith(nom));
const cliquer = async (nom: string) => { const b = bouton(nom); if (!b) throw new Error(`Bouton absent : ${nom} dans ${carte().textContent}`); await act(async () => b.click()); };
const rendre = (plus = {}) => vue.render(<UserContextMenu userId="@alice:hs:APPAREIL" userName="Alice" onClose={fermer} {...plus} />);

beforeEach(() => {
  vi.clearAllMocks();
  niveaux.moi = { "!salon": 100, "!vocal": 0 };
  niveaux.elle = {};
  serveur.versions = [];
  useAdminStore.setState({ isAdmin: false });
  useAuthStore.setState({ credentials: { userId: "@moi:hs", displayName: "Moi", homeserverUrl: "https://hs", accessToken: "", deviceId: "D" } });
  useAppStore.setState({ activeChannel: "!salon", connectedVoiceChannel: null });
  useMatrixStore.setState({ pinnedVersion: 0, channels: [salon("!salon"), salon("!mp", { isDM: true }), salon("!vocal", { hasVoice: true })] as never });
  useLiveKitStore.setState({ participants: [] });
  useSettingsStore.setState({ volumesParticipants: {} });
});

it("montre la carte de profil : bannière, compte sans l'appareil, rôle, salons en commun hors MP", async () => {
  await rendre();
  expect(carte().querySelector("img")?.getAttribute("src")).toBe("sion-media://banniere");
  expect(carte().textContent).toContain("@alice:hs");
  expect(carte().textContent).not.toContain("APPAREIL");
  expect(carte().querySelector(".sion-membre-role")?.textContent).toBe("Membre");
  await cliquer("1 salon en commun");
  expect([...carte().querySelectorAll(".sion-membre-salons button")].map((b) => b.textContent)).toEqual(["# salon"]);
});

it("mon propre profil n'a aucune action", async () => {
  await rendre({ userId: "@moi:hs", userName: "Moi" });
  expect(carte().querySelector(".sion-membre-rapides")).toBeNull();
  expect(carte().querySelector(".sion-membre-lignes")).toBeNull();
});

it("la version annoncée n'est montrée qu'aux administrateurs du salon", async () => {
  await rendre();
  const version = () => carte().querySelector("[data-version-client]")?.textContent;
  expect(version()).toBeUndefined();
  serveur.versions = [{ userId: "@bob:hs", version: "1.0", os: "Windows", ts: 2 }, { userId: "@alice:hs", version: "2.1.0", os: "?", ts: 1 }];
  await act(async () => useMatrixStore.setState({ pinnedVersion: 1 }));
  expect(version()).toBe("Sion 2.1.0");
  serveur.lire.mockClear();
  niveaux.moi = { "!salon": 50 };
  await act(async () => useMatrixStore.setState({ pinnedVersion: 2 }));
  expect(version()).toBeUndefined();
  expect(serveur.lire).not.toHaveBeenCalled();
});

it("ouvre le message privé et envoie le poke dedans", async () => {
  await rendre();
  await cliquer("Message");
  expect(useAppStore.getState().activeChannel).toBe("!mp");
  expect(fermer).toHaveBeenCalledTimes(1);
  await rendre();
  await cliquer("Poke");
  expect(serveur.sendPoke).toHaveBeenCalledWith("!mp");
});

it("bannir demande confirmation, transmet la raison, et un échec reste affiché", async () => {
  await rendre();
  await cliquer("Modération");
  await cliquer("Bannir du salon");
  expect(serveur.banUser).not.toHaveBeenCalled();
  expect(carte().textContent).toContain("Bannir Alice du salon ?");
  const champ = carte().querySelector("input")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(champ, " spam ");
    champ.dispatchEvent(new Event("input", { bubbles: true }));
  });
  serveur.banUser.mockRejectedValueOnce(new Error("refusé"));
  await cliquer("Bannir");
  expect(serveur.banUser).toHaveBeenCalledWith("!salon", "@alice:hs", "spam");
  expect(fermer).not.toHaveBeenCalled();
  expect(document.querySelector('[role="alert"]')?.textContent).toContain("échoué");
  await cliquer("Bannir");
  expect(fermer).toHaveBeenCalledTimes(1);
});

it("les droits sont ceux du salon d'où la carte est ouverte, pas du salon affiché", async () => {
  await rendre({ salon: "!vocal" });
  expect(bouton("Modération")).toBeUndefined();
  niveaux.moi = { "!salon": 0, "!vocal": 100 };
  await rendre({ salon: "!vocal", userName: "Alice B" });
  await cliquer("Modération");
  await cliquer("Expulser du salon");
  await cliquer("Expulser");
  expect(serveur.kickUser).toHaveBeenCalledWith("!vocal", "@alice:hs", undefined);
});

it("sort du vocal un autre admin, dans le salon vocal, seulement s'il y est", async () => {
  niveaux.moi = { "!salon": 100, "!vocal": 100 };
  niveaux.elle = { "!salon": 100, "!vocal": Infinity };
  await rendre();
  expect(bouton("Exclure du vocal")).toBeUndefined();
  expect(bouton("Modération")).toBeUndefined();
  await act(async () => {
    useAppStore.setState({ connectedVoiceChannel: "!vocal" });
    useLiveKitStore.setState({ participants: [{ identity: "@alice:hs:APPAREIL", connectionQuality: "good" }] as never });
  });
  await cliquer("Exclure du vocal");
  await cliquer("Kick");
  expect(core.envoyerEvenement).toHaveBeenCalledWith("!vocal", "com.sion.voice_kick", { kicked_user: "@alice:hs", kicked_by: "@moi:hs", kicked_by_name: "Moi", reason: "" });
});

it("couper son son ne ferme pas la carte et garde le volume", async () => {
  await rendre();
  expect(carte().querySelector('input[type="range"]')).toBeNull();
  await cliquer("Couper son son (pour moi)");
  expect(useSettingsStore.getState().volumesParticipants["@alice:hs"]).toMatchObject({ coupe: true, volume: 1 });
  expect(bouton("Rétablir son son")?.getAttribute("aria-pressed")).toBe("true");
  expect(fermer).not.toHaveBeenCalled();
});

it("suspendre le compte demande confirmation à l'admin du serveur", async () => {
  useAdminStore.setState({ isAdmin: true });
  niveaux.moi = {};
  await rendre();
  await cliquer("Modération");
  await cliquer("Suspendre le compte");
  expect(admin.suspendUser).not.toHaveBeenCalled();
  await cliquer("Suspendre");
  expect(admin.suspendUser).toHaveBeenCalledWith("@alice:hs", true);
});

it("le Retour du téléphone annule d'abord la confirmation", async () => {
  await rendre();
  await cliquer("Modération");
  await cliquer("Bannir du salon");
  const retour = () => { const e = new Event(EVENEMENT_FERMER_MENU, { cancelable: true }); act(() => { window.dispatchEvent(e); }); return e.defaultPrevented; };
  expect(retour()).toBe(true);
  expect(carte().querySelector(".sion-membre-entete")).not.toBeNull();
  expect(retour()).toBe(false);
});
