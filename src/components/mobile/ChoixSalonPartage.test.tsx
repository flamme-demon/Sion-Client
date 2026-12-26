import { act } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { montage } from "../../test/interface";
import type { Channel } from "../../types/matrix";

const service = vi.hoisted(() => ({
  canSendMessage: vi.fn((salon: string) => salon !== "!lecture"),
  getMaxUploadSize: vi.fn(async () => 1000),
}));
vi.mock("../../services/matrixService", async (original) => ({ ...(await original<object>()), ...service }));
import "../../test/traductions";

import { installerPartagesRecus, usePartageRecuStore } from "../../services/partageRecu";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { ChoixSalonPartage } from "./ChoixSalonPartage";

const salon = (id: string, name: string, lastActivity: number, plus: Partial<Channel> = {}): Channel =>
  ({ id, name, lastActivity, hasVoice: false, voiceUsers: [], createdAt: 0, ...plus });

const contenus: Record<number, string[]> = {};
const vue = montage();
const dialogue = () => document.querySelector(".sion-partage");
const lignes = () => [...document.querySelectorAll(".sion-partage-liste strong")].map((n) => n.textContent);
const choisir = (nom: string) => act(async () => {
  [...document.querySelectorAll<HTMLButtonElement>(".sion-partage-liste button")].find((b) => b.textContent?.includes(nom))!.click();
});
const parti = () => vi.waitFor(async () => { await act(async () => {}); expect(dialogue()).toBeNull(); });
const recevoir = (partage: object) => act(async () => {
  (window as unknown as { __SION_PARTAGE_RECU__: (json: string) => void }).__SION_PARTAGE_RECU__(JSON.stringify({ fichiers: [], texte: "", ignores: 0, ...partage }));
});
let retirer: () => void;

beforeEach(() => {
  useMatrixStore.setState({
    loadRoomHistory: vi.fn(),
    channels: [
      salon("!espace", "Famille", 99, { isSpace: true, spaceChildren: ["!photos"] }),
      salon("!photos", "photos", 1),
      salon("!ami", "Alice", 5, { isDM: true }),
      salon("!lecture", "annonces", 9),
      salon("!sons", "sons", 9, { isSoundboard: true }),
      salon("!reunion", "réunion", 9, { isTranscript: true }),
      salon("!porte", "invitation", 9, { membership: "invite" }),
    ],
  } as never);
  useAppStore.setState({ pendingFiles: [], texteRecu: null, activeChannel: "", fileError: null });
  window.__SION_PARTAGE__ = {
    partagerLien: () => true,
    lireRecu: (id) => { const m = contenus[id]; if (!m) throw new Error("illisible"); return m.shift() ?? ""; },
    oublierRecu: vi.fn(),
  };
  retirer = installerPartagesRecus();
});
afterEach(() => { retirer(); usePartageRecuStore.setState({ partage: null }); delete window.__SION_PARTAGE__; });

it("ne propose que les salons où écrire, le plus récent d'abord", async () => {
  await vue.render(<ChoixSalonPartage />);
  expect(dialogue()).toBeNull();
  await recevoir({ texte: "https://sion.test/" });
  expect(lignes()).toEqual(["Alice", "photos"]);
  // La recherche porte aussi sur le nom de l'espace.
  const champ = document.querySelector<HTMLInputElement>(".sion-partage input")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(champ, "famille");
    champ.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(lignes()).toEqual(["photos"]);
});

it("met les fichiers et le texte dans la zone de saisie, sans rien envoyer", async () => {
  contenus[4] = [btoa("abc"), btoa("de")];
  await vue.render(<ChoixSalonPartage />);
  await recevoir({ fichiers: [{ id: 4, nom: "chat.jpg", type: "image/jpeg", taille: -1 }], texte: "regarde" });
  await choisir("photos");
  await parti();
  const { pendingFiles, activeChannel, mobileView, texteRecu, fileError } = useAppStore.getState();
  expect([activeChannel, mobileView, texteRecu, fileError]).toEqual(["!photos", "chat", "regarde", null]);
  expect(pendingFiles.map((f) => [f.name, f.mimeType, f.size])).toEqual([["chat.jpg", "image/jpeg", 5]]);
  expect(window.__SION_PARTAGE__!.oublierRecu).toHaveBeenCalled();
});

it("nomme les fichiers trop lourds ou illisibles, et garde les autres", async () => {
  contenus[1] = [btoa("ok")];
  contenus[2] = [btoa("jamais lu")];
  await vue.render(<ChoixSalonPartage />);
  await recevoir({ fichiers: [
    { id: 1, nom: "a.png", type: "image/png", taille: 2 },
    { id: 2, nom: "film.mp4", type: "video/mp4", taille: 5000 },
    { id: 3, nom: "perdu.vcf", type: "text/x-vcard", taille: 10 },
  ] });
  await choisir("Alice");
  await parti();
  expect(useAppStore.getState().pendingFiles.map((f) => f.name)).toEqual(["a.png"]);
  expect(contenus[2]).toHaveLength(1);
  expect(useAppStore.getState().fileError).toMatch(/film\.mp4.*perdu\.vcf/s);
});

it("fermer oublie le partage", async () => {
  await vue.render(<ChoixSalonPartage />);
  await recevoir({ texte: "note" });
  await act(async () => document.querySelector<HTMLButtonElement>(".sion-partage header button")!.click());
  expect(dialogue()).toBeNull();
  expect(useAppStore.getState().texteRecu).toBeNull();
});
