import "../test/interface";
import { beforeEach, expect, it, vi } from "vitest";
import { listMemes, modifierMeme } from "./memeboardService";

const contexte = vi.hoisted(() => ({
  memes: [] as unknown[],
  modifierRust: vi.fn(),
}));
vi.mock("./matrixCore", () => ({
  memes: async () => contexte.memes, modifierMeme: contexte.modifierRust,
}));
vi.mock("./matrixService", () => ({ findSoundboardRoom: async () => "!memes" }));

beforeEach(() => {
  contexte.memes = [];
  contexte.modifierRust.mockReset().mockResolvedValue(undefined);
});

it("reste compatible avec le binaire natif précédent, sans champ category", async () => {
  contexte.memes = [{ eventId: "$ancien" }, { eventId: "$cat", category: " Films / Comédie " }];
  expect((await listMemes()).map((m) => m.category)).toEqual(["Autre", "Films/Comédie"]);
});

it("l'édition native transmet le chemin normalisé ; une édition historique conserve la catégorie", async () => {
  await modifierMeme("$m", "Chat", null, " Films / Comédie ");
  expect(contexte.modifierRust).toHaveBeenLastCalledWith("$m", "Chat", null, "Films/Comédie", "!memes");
  await modifierMeme("$m", "Matou", null);
  expect(contexte.modifierRust).toHaveBeenLastCalledWith("$m", "Matou", null, undefined, "!memes");
});
