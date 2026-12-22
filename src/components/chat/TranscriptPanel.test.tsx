import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import { montage } from "../../test/interface";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useTranscriptStore } from "../../stores/useTranscriptStore";
import type { Channel } from "../../types/matrix";
import { TranscriptPanel } from "./TranscriptPanel";

const core = vi.hoisted(() => ({ historiqueFiltre: vi.fn() }));
vi.mock("../../i18n", () => ({ default: { t: (key: string) => key } }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key, i18n: { language: "fr" } }) }));
vi.mock("../../services/matrixCore", () => core);
vi.mock("../../services/voiceChannelSounds", () => ({}));
vi.mock("../../services/matrixService", () => ({ getRoomMembers: () => [{ userId: "@emma:hs", displayName: "Emma" }] }));
vi.mock("./MarkdownRenderer", () => ({ MarkdownRenderer: ({ content }: { content: string }) => <article>{content}</article> }));

const vue = montage();
const HIER = Date.now() - 24 * 3600 * 1000;
const ev = (salon: string, type: string, content: object, n: number, sender = "@emma:hs") =>
  ({ salon, type: `com.sion.transcript${type}`, sender, ts: HIER + n, eventId: `${salon}-${type}-${n}`, content });
const phrase = (salon: string, text: string, n: number) => ev(salon, "", { text, t0: HIER + n, t1: HIER + n, session: "s" }, n);
const resume = (salon: string, text: string, complete: boolean, n: number) => ev(salon, ".summary", { session: "s", text, complete, generated_at: HIER + n }, n);
const cycle = (salon: string, action: string, ts: number) => ev(salon, ".session", { action, id: "s", ts }, 0);
let serveur: Record<string, ReturnType<typeof ev>[]>;

const salon = (id: string, hasVoice: boolean) => ({ id, name: id, hasVoice, voiceUsers: [], createdAt: 0, lastActivity: 0 }) as Channel;
beforeEach(() => {
  vi.clearAllMocks();
  serveur = {
    "!r1": [cycle("!r1", "start", HIER), phrase("!r1", "Bonjour à tous", 1), phrase("!r1", "On commence", 2), phrase("!r1", "On commence", 2),
      ev("!r1", "", {}, 3), resume("!r1", "Compte rendu complet", true, 4), resume("!r1", "Compte rendu partiel", false, 5), cycle("!r1", "end", HIER + 60_000)],
    "!r2": [cycle("!r2", "start", Date.now() - 60_000), phrase("!r2", "En direct", 1)],
  };
  core.historiqueFiltre.mockImplementation(async (id: string) => serveur[id] ?? []);
  useAppStore.setState({ activeChannel: "!vocal", connectedVoiceChannel: null });
  useMatrixStore.setState({ channels: [salon("!vocal", true), salon("!texte", false)] });
  useTranscriptStore.getState().vider();
  useTranscriptStore.getState().definirReunions([
    { salon: "!r2", parent: "!vocal", creeLe: Date.now() }, { salon: "!r1", parent: "!vocal", creeLe: HIER }, { salon: "!autre", parent: "!autre-vocal", creeLe: 1 },
  ]);
});
const lignes = () => [...vue.container.querySelectorAll<HTMLElement>(".sion-transcript-session")];

it("liste hors appel les réunions du salon affiché et montre celles qui ont un résumé", async () => {
  await vue.render(<TranscriptPanel />);
  expect(lignes()).toHaveLength(2);
  await act(() => vi.waitFor(() => expect(lignes()[1].textContent).toContain("transcript.summaryAvailable")));
  expect(lignes()[0].textContent).toContain("transcript.sessionOngoing");
  expect(lignes()[0].textContent).not.toContain("transcript.summaryAvailable");
  expect(core.historiqueFiltre).not.toHaveBeenCalledWith("!autre", expect.anything());
});

it("ouvre une réunion sur son résumé complet, puis montre la transcription sans doublon ni phrase supprimée", async () => {
  await vue.render(<TranscriptPanel />);
  await vue.click(".sion-transcript-session:last-child");
  expect(vue.container.querySelector("article")!.textContent).toBe("Compte rendu complet");
  await vue.click(".sion-transcript-onglets button:last-child");
  expect([...vue.container.querySelectorAll(".sion-transcript-texte")].map((e) => e.textContent)).toEqual(["Bonjour à tous", "On commence"]);
  expect(vue.container.querySelector(".sion-transcript-segment")!.textContent).toContain("Emma");
  await vue.click(".sion-transcript-entete button");
  expect(lignes()).toHaveLength(2);
});

it("suit une réunion en cours, sauf pendant la relecture d'un ancien passage", async () => {
  await vue.render(<TranscriptPanel />);
  await vue.click(".sion-transcript-session");
  expect(vue.container.textContent).toContain("transcript.summaryLater");
  const liste = vue.container.querySelector<HTMLDivElement>(".sion-transcript-liste")!;
  Object.defineProperties(liste, { scrollHeight: { value: 1000 }, clientHeight: { value: 100 } });
  const arrive = (n: number) => act(async () => useTranscriptStore.getState().addEntry({
    id: `$${n}`, roomId: "!r2", senderId: "@emma:hs", senderName: "emma", text: `phrase ${n}`, t0: Date.now() + n, t1: 0, sessionId: "s" }));
  const defiler = (haut: number) => act(async () => { liste.scrollTop = haut; liste.dispatchEvent(new Event("scroll", { bubbles: true })); });
  await defiler(900);
  await arrive(1);
  expect(liste.scrollTop).toBe(1000);
  await defiler(200);
  await arrive(2);
  expect(liste.scrollTop).toBe(200);
  expect(liste.textContent).toContain("phrase 2");
});

it("dit quand une réunion ne se charge pas et permet de réessayer", async () => {
  vi.spyOn(console, "warn").mockImplementation(() => {});
  core.historiqueFiltre.mockRejectedValue(new Error("hors ligne"));
  await vue.render(<TranscriptPanel />);
  await vue.click(".sion-transcript-session:last-child");
  expect(vue.container.textContent).toContain("transcript.loadFailed");
  core.historiqueFiltre.mockImplementation(async (id: string) => serveur[id]);
  await vue.click(".sion-transcript-note button");
  expect(vue.container.querySelector("article")).not.toBeNull();
});

it("explique d'où viennent les réunions quand il n'y en a pas", async () => {
  useAppStore.setState({ activeChannel: "!texte" });
  await vue.render(<TranscriptPanel />);
  expect(vue.container.textContent).toBe("transcript.noMeetings");
});
