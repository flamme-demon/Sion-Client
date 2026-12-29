/** @vitest-environment jsdom */
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({ etatVoix: vi.fn(), republierVoix: vi.fn() }));
vi.mock("./matrixCore", () => core);
import { publishLocalVoiceState, removeCallMemberEvent, republishCallMember, sendCallMemberEvent } from "./matrixService";

const ROOM = "!voice:hs";
beforeEach(() => {
  vi.useFakeTimers();
  removeCallMemberEvent(ROOM);
  core.etatVoix.mockReset().mockResolvedValue(undefined);
  core.republierVoix.mockReset().mockResolvedValue(true);
});
afterEach(() => vi.useRealTimers());

it("regroupe les bascules rapides et ne réécrit l'appartenance que pendant un appel", async () => {
  publishLocalVoiceState({ muted: true });
  await vi.advanceTimersByTimeAsync(1_000);
  expect(core.etatVoix).not.toHaveBeenCalled();

  sendCallMemberEvent(ROOM);
  publishLocalVoiceState({ muted: false });
  publishLocalVoiceState({ deafened: true });
  await vi.advanceTimersByTimeAsync(1_000);
  expect(core.etatVoix).toHaveBeenCalledExactlyOnceWith(false, true);
});

it("n'écrit rien quand l'état annoncé n'a pas changé", async () => {
  sendCallMemberEvent(ROOM);
  publishLocalVoiceState({ muted: false, deafened: false });
  await vi.advanceTimersByTimeAsync(1_000);
  expect(core.etatVoix).not.toHaveBeenCalled();
});

it("quitter l'appel oublie le salon et remet micro et sourdine à zéro", async () => {
  sendCallMemberEvent(ROOM);
  publishLocalVoiceState({ muted: true, deafened: true });
  removeCallMemberEvent(ROOM);
  await vi.advanceTimersByTimeAsync(1_000);
  expect(core.etatVoix).not.toHaveBeenCalled();
  sendCallMemberEvent(ROOM);
  publishLocalVoiceState({ muted: true });
  await vi.advanceTimersByTimeAsync(1_000);
  expect(core.etatVoix).toHaveBeenCalledExactlyOnceWith(true, false);
});

it("compte un salon republié seulement si le cœur est en appel", async () => {
  expect(await republishCallMember()).toBe(1);
  core.republierVoix.mockResolvedValue(false);
  expect(await republishCallMember()).toBe(0);
});
