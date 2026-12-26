import { expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn().mockResolvedValue("$edit"));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import { editMessage } from "./matrixService";

it("fait éditer le message par le cœur, qui garde la pièce jointe d'origine", async () => {
  await editMessage("!room:hs", "$photo", "légende");
  expect(invoke).toHaveBeenCalledWith("matrix_editer", { salon: "!room:hs", cible: "$photo", texte: "légende" });
});
