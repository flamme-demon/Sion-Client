import "../test/interface";
import { beforeEach, expect, it, vi } from "vitest";
import { listMemes, modifierMeme } from "./memeboardService";

const contexte = vi.hoisted(() => ({
  rust: false, evenements: [] as unknown[], memes: [] as unknown[],
  modifierRust: vi.fn(),
}));
vi.mock("./moteur", () => ({ moteurRust: () => contexte.rust }));
vi.mock("./matrixCore", () => ({
  memes: async () => contexte.memes, modifierMeme: contexte.modifierRust,
}));
vi.mock("./matrixService", () => ({
  getMatrixClient: () => ({ getRoom: () => ({}) }),
  findSoundboardRoom: async () => "!memes",
  mxcToHttp: () => null,
}));
vi.mock("./soundboardService", () => ({ fetchSoundboardMessages: async () => contexte.evenements }));

const evenement = (id: string, category?: unknown) => ({
  getId: () => id, getSender: () => "@alice:hs", getTs: () => 1,
  getContent: () => ({ url: "mxc://hs/m", body: "m.mp4", "com.sion.meme": { label: "Chat", category } }),
});
beforeEach(() => {
  contexte.rust = false;
  contexte.evenements = [];
  contexte.memes = [];
  contexte.modifierRust.mockReset().mockResolvedValue(undefined);
});

it("les anciens mèmes et les catégories invalides sont rangés dans Autre", async () => {
  contexte.evenements = [evenement("$ancien"), evenement("$vide", " / "), evenement("$invalide", 42), evenement("$cat", " Films // Comédie ")];
  expect((await listMemes()).map((m) => [m.eventId, m.category])).toEqual([
    ["$ancien", "Autre"], ["$vide", "Autre"], ["$invalide", "Autre"], ["$cat", "Films/Comédie"],
  ]);
});

it("reste compatible avec le binaire natif précédent, sans champ category", async () => {
  contexte.rust = true;
  contexte.memes = [{ eventId: "$ancien" }, { eventId: "$cat", category: " Films / Comédie " }];
  expect((await listMemes()).map((m) => m.category)).toEqual(["Autre", "Films/Comédie"]);
});

it("l'édition native transmet le chemin normalisé ; une édition historique conserve la catégorie", async () => {
  contexte.rust = true;
  await modifierMeme("$m", "Chat", null, " Films / Comédie ");
  expect(contexte.modifierRust).toHaveBeenLastCalledWith("$m", "Chat", null, "Films/Comédie", "!memes");
  await modifierMeme("$m", "Matou", null);
  expect(contexte.modifierRust).toHaveBeenLastCalledWith("$m", "Matou", null, undefined, "!memes");
});
