import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({ banniere: vi.fn(async (): Promise<string | null> => null), changerBanniere: vi.fn(async (f: File | null) => (f ? "sion-media://b" : null)), politiqueMotDePasse: vi.fn(async () => { throw new Error("x"); }) }));
const service = vi.hoisted(() => ({ setDisplayName: vi.fn(async () => {}), getDevices: vi.fn(async (): Promise<{ devices: { device_id: string; display_name?: string }[] }> => ({ devices: [] })), getMatrixClient: () => null }));
vi.mock("../../i18n", () => import("../../test/traductions"));
vi.mock("../../services/moteur", () => ({ moteurRust: () => true }));
vi.mock("../../utils/plateforme", () => ({ SUR_ANDROID: true, plateformeLocale: () => "android" }));
vi.mock("../../services/matrixCore", () => core);
vi.mock("../../services/matrixService", () => service);
vi.mock("../../hooks/useIsMobile", () => ({ useIsMobile: () => true }));
vi.mock("../../hooks/usePageCompte", () => ({ usePageCompte: () => null }));
vi.mock("../qr/ConnexionTelephoneModal", () => ({ ConnexionTelephoneModal: () => null }));

import { montage } from "../../test/interface";
import "../../test/traductions";
import { useAppStore } from "../../stores/useAppStore";
import { useAuthStore } from "../../stores/useAuthStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { AccountPopover } from "./AccountPopover";

const vue = montage();
const bouton = (nom: string) => [...vue.container.querySelectorAll("button")].find((b) => b.textContent?.includes(nom));
beforeEach(() => {
  vi.clearAllMocks();
  useAppStore.setState({ showAccountPanel: true });
  useMatrixStore.setState({ needsVerification: false });
  useAuthStore.setState({ credentials: { userId: "@lea:sion.test", displayName: "Léa", homeserverUrl: "https://sion.test", accessToken: "", deviceId: "D" } });
});

it("montre la carte de profil et des rubriques repliées", async () => {
  await vue.render(<AccountPopover />);
  expect(vue.container.textContent).toContain("@lea:sion.test");
  expect(bouton("Ajouter une bannière")).toBeDefined();
  for (const nom of ["Mot de passe", "Clé de récupération", "Appareils et sessions", "Utilisateurs ignorés"]) {
    expect(bouton(nom)?.getAttribute("aria-expanded"), nom).toBe("false");
  }
  await act(async () => bouton("Mot de passe")!.click());
  expect(vue.container.querySelectorAll('input[type="password"]')).toHaveLength(2);
});

it("cache la clé de récupération sur un appareil non vérifié", async () => {
  useMatrixStore.setState({ needsVerification: true });
  await vue.render(<AccountPopover />);
  expect(bouton("Clé de récupération")).toBeUndefined();
});

it("n'enregistre un nom que changé et non vide", async () => {
  await vue.render(<AccountPopover />);
  const champ = vue.container.querySelector<HTMLInputElement>(".sion-compte-nom input")!;
  const saisir = (valeur: string) => act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(champ, valeur);
    champ.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(vue.container.querySelector(".sion-compte-enregistrer")).toBeNull();
  await saisir("  ");
  expect(vue.container.querySelector(".sion-compte-enregistrer")).toBeNull();
  await saisir(" Lou ");
  await vue.click(".sion-compte-enregistrer");
  expect(service.setDisplayName).toHaveBeenCalledWith("Lou");
});

it("retire une bannière existante", async () => {
  core.banniere.mockResolvedValue("sion-media://b");
  await vue.render(<AccountPopover />);
  await act(async () => {});
  await act(async () => bouton("Retirer")!.click());
  expect(core.changerBanniere).toHaveBeenCalledWith(null);
  expect(bouton("Ajouter une bannière")).toBeDefined();
});

it("montre la session de cet appareil même quand elle est seule", async () => {
  service.getDevices.mockResolvedValue({ devices: [{ device_id: "D", display_name: "Sion Android" }] });
  await vue.render(<AccountPopover />);
  await act(async () => bouton("Appareils et sessions")!.click());
  expect(vue.container.textContent).toContain("Sion Android");
  expect(vue.container.textContent).toContain("Aucune autre session active");
});

it("place cet appareil en tête des sessions", async () => {
  service.getDevices.mockResolvedValue({ devices: [{ device_id: "PC", display_name: "Bureau" }, { device_id: "D", display_name: "Téléphone" }] });
  await vue.render(<AccountPopover />);
  await act(async () => bouton("Appareils et sessions")!.click());
  const texte = vue.container.textContent!;
  expect(texte.indexOf("Téléphone")).toBeLessThan(texte.indexOf("Bureau"));
  expect(texte).not.toContain("Aucune autre session active");
});
