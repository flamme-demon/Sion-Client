import "../test/interface";
import { expect, it, vi } from "vitest";
import { getRoomMembers } from "./matrixService";

const details = vi.hoisted(() => ({ lire: vi.fn() }));
vi.mock("./cacheRust", () => ({ detailsSalon: details.lire }));

it("conserve la présence du cœur et reste compatible avec le binaire sans ce champ", () => {
  details.lire.mockReturnValue({ membres: [
    { userId: "@actif:hs", displayName: "Actif", avatarUrl: null, presence: "unavailable" },
    { userId: "@sans:hs", displayName: "Sans présence", avatarUrl: null },
  ] });
  expect(getRoomMembers("!salon").map((m) => m.presence)).toEqual(["unavailable", undefined]);
});
