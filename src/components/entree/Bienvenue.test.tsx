import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({
  annuairePublic: vi.fn(), apercuAcces: vi.fn(), demanderAcces: vi.fn(async () => "!e"), banniere: vi.fn(async () => null), changerBanniere: vi.fn(),
}));
const service = vi.hoisted(() => ({
  setDisplayName: vi.fn(async () => {}), setAvatar: vi.fn(), regenerateRecoveryKey: vi.fn(async () => "NEUV ELLE"), checkNeedsBootstrap: vi.fn(async () => true),
  bootstrapAll: vi.fn(), checkSuspended: vi.fn(async () => false),
}));
const espaces = vi.hoisted(() => ({ creerEspace: vi.fn(async () => "!neuf"), rejoindreEspace: vi.fn(async () => ({ id: "!e" })) }));
vi.mock("../../i18n", () => import("../../test/traductions"));
vi.mock("../../services/moteur", () => ({ moteurRust: () => true }));
vi.mock("../../services/matrixCore", () => core);
vi.mock("../../services/matrixService", () => service);
vi.mock("../../services/espacesService", () => espaces);

import { montage } from "../../test/interface";
import "../../test/traductions";
import { useAuthStore } from "../../stores/useAuthStore";
import { useBienvenueStore } from "../../stores/useBienvenueStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { Bienvenue } from "./Bienvenue";

const vue = montage();
const LEA = "@lea:sion.test";
const texte = () => vue.container.textContent ?? "";
const bouton = (nom: string) => [...vue.container.querySelectorAll("button")].find((b) => b.textContent === nom);
const cliquer = async (nom: string) => { await act(async () => bouton(nom)!.click()); };
const saisir = async (valeur: string) => {
  const champ = vue.container.querySelector<HTMLInputElement>("form input")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(champ, valeur);
    champ.dispatchEvent(new Event("input", { bubbles: true }));
  });
};
const ouvrir = async (etape: 0 | 1 | 2) => {
  useBienvenueStore.getState().aller(etape);
  await vue.render(<Bienvenue />);
};

beforeEach(() => {
  vi.clearAllMocks();
  useAuthStore.setState({ credentials: { userId: LEA, displayName: LEA, homeserverUrl: "https://sion.test", accessToken: "", deviceId: "D" } });
  useMatrixStore.setState({ generatedRecoveryKey: null, bootstrapStep: "idle", chiffrementLu: true, needsVerification: false, channels: [] });
  useBienvenueStore.getState().commencer(LEA);
});

it("exige que la clé soit rangée, puis ne la redemande plus", async () => {
  useMatrixStore.setState({ generatedRecoveryKey: "EsTc 6Lyj Vz5G", bootstrapStep: "showRecoveryKey" });
  await ouvrir(0);
  expect(texte()).toContain("EsTc6LyjVz5G");
  expect(bouton("Continuer")!.disabled).toBe(true);
  await act(async () => vue.container.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click());
  await cliquer("Continuer");
  expect(texte()).toContain("Ton profil");
  expect(useMatrixStore.getState().generatedRecoveryKey).toBeNull();
  expect(JSON.parse(localStorage.getItem("sion_bienvenue")!)).toEqual({ utilisateur: LEA, etape: 1 });
});

it("ne remplace une clé perdue qu'à la demande", async () => {
  await ouvrir(0);
  expect(texte()).toContain("Crée-en une nouvelle");
  expect(service.regenerateRecoveryKey).not.toHaveBeenCalled();
  await cliquer("Créer ma clé");
  expect(texte()).toContain("NEUVELLE");
});

it("attend le chiffrement avant de dire qu'une clé manque", async () => {
  useMatrixStore.setState({ chiffrementLu: false });
  await ouvrir(0);
  expect(texte()).toContain("Création de ta clé");
  expect(bouton("Créer ma clé")).toBeUndefined();
});

it("laisse continuer si la clé n'a pas pu être créée", async () => {
  useMatrixStore.setState({ needsVerification: true });
  await ouvrir(0);
  expect(texte()).toContain("n'a pas pu être créée");
  await cliquer("Continuer sans clé");
  expect(useBienvenueStore.getState().etape).toBe(1);
});

it("saute la clé d'un compte qui en a déjà une", async () => {
  service.checkNeedsBootstrap.mockResolvedValueOnce(false);
  useMatrixStore.setState({ needsVerification: true });
  await ouvrir(0);
  expect(texte()).toContain("Ton profil");
});

it("propose un nom sans le serveur et l'enregistre", async () => {
  await ouvrir(1);
  await cliquer("Continuer");
  expect(service.setDisplayName).toHaveBeenCalledWith("lea");
  expect(useBienvenueStore.getState().etape).toBe(2);
});

it("reste sur le profil si le nom est refusé", async () => {
  service.setDisplayName.mockRejectedValueOnce(new Error("réseau"));
  await ouvrir(1);
  await cliquer("Continuer");
  expect(texte()).toContain("n'a pas pu être enregistré");
  expect(useBienvenueStore.getState().etape).toBe(1);
});

it("rejoint un espace public et demande l'accès à un espace sur demande", async () => {
  await ouvrir(2);
  await act(async () => vue.container.querySelector<HTMLButtonElement>(".sion-bienvenue-choix")!.click());
  core.apercuAcces.mockResolvedValueOnce({ id: "!e", nom: "Bande", espace: true, regle: "public", adhesion: null });
  await saisir("#bande:sion.test");
  await cliquer("Rejoindre");
  expect(texte()).toContain("Tu as rejoint Bande.");
  core.apercuAcces.mockResolvedValueOnce({ id: "!e", nom: "Club", espace: true, regle: "knock", adhesion: null });
  await cliquer("Rejoindre");
  expect(core.demanderAcces).toHaveBeenCalledWith("#bande:sion.test", []);
  expect(espaces.rejoindreEspace).toHaveBeenCalledOnce();
  expect(texte()).toContain("Demande envoyée à Club");
});

it("refuse un salon, liste les espaces publics, puis se termine", async () => {
  core.annuairePublic.mockResolvedValue([
    { room_id: "!a", name: "Jeux", room_type: "m.space", num_joined_members: 3 },
    { room_id: "!b", name: "Général", num_joined_members: 9 },
  ]);
  await ouvrir(2);
  const choix = vue.container.querySelectorAll<HTMLButtonElement>(".sion-bienvenue-choix");
  await act(async () => choix[1].click());
  expect(texte()).toContain("Jeux");
  expect(texte()).not.toContain("Général");
  core.apercuAcces.mockResolvedValueOnce({ id: "!b", nom: "Général", espace: false, regle: "public", adhesion: null });
  await cliquer("Rejoindre");
  expect(espaces.rejoindreEspace).not.toHaveBeenCalled();
  expect(vue.container.querySelector('[role="alert"]')).not.toBeNull();
  await cliquer("Terminer");
  expect(useBienvenueStore.getState().utilisateur).toBeNull();
  expect(localStorage.getItem("sion_bienvenue")).toBeNull();
});
