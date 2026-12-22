// @vitest-environment jsdom
import { expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../utils/plateforme", () => ({ SUR_ANDROID: true }));

import { deposer, MORCEAU } from "./depot";

it("sous Android, dépose le fichier en morceaux base64 qui se suivent", async () => {
  invoke.mockResolvedValue("/tmp/sion-media/sion_in_1.png");
  const octets = new Uint8Array(MORCEAU + 2).fill(7);
  expect(await deposer(new File([octets], "Photo.PNG"))).toBe("/tmp/sion-media/sion_in_1.png");
  const headers = { headers: { "x-sion-ext": "png" } };
  expect(invoke).toHaveBeenCalledTimes(2);
  const [premier, second] = invoke.mock.calls;
  expect(atob(premier[1].base64)).toHaveLength(MORCEAU);
  expect(premier[1].suite).toBeNull();
  expect(premier[2]).toEqual(headers);
  expect(second).toEqual(["stage_media", { base64: btoa("\x07\x07"), suite: "/tmp/sion-media/sion_in_1.png" }, headers]);
});

it("dépose aussi un fichier vide", async () => {
  invoke.mockReset().mockResolvedValue("/tmp/x");
  await deposer(new File([], "vide.txt"));
  expect(invoke).toHaveBeenCalledTimes(1);
});
