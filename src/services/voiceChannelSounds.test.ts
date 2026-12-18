import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
const mocks = vi.hoisted(() => ({ play: vi.fn(), bundled: vi.fn(), stop: vi.fn() }));
let appState: { isDeafened: boolean; connectedVoiceChannel: string | null };
let settingsState: { voiceChannelSounds: boolean; muteSoundsWhenDeafened: boolean };
vi.mock("../stores/useSettingsStore", () => ({ useSettingsStore: { getState: () => settingsState } }));
vi.mock("../stores/useAppStore", () => ({ useAppStore: { getState: () => appState } }));
vi.mock("@tauri-apps/plugin-log", () => ({ info: vi.fn(async () => undefined) }));
vi.mock("./soundboardService", () => ({ decodeNativeSoundboardPcm: (...args: unknown[]) => mocks.bundled(...args) }));
vi.mock("./nativeAudioPlayback", () => ({ playNativePcm: mocks.play, tonePcm: () => "AAABAA==" }));
import {
  previewCue, resetVoiceCues, onParticipantJoined, onParticipantLeft, remplacerLecturePourTests,
  noteConnectionLost, noteRaisonDepart, primeActionCues, playMuteCue, playUnmuteCue, playJoinCue,
  viderSonsDecodesPourTests,
} from "./voiceChannelSounds";
type Decode = { pcmB64: string; durationMs: number };
const DECODE: Decode = { pcmB64: "AAAA", durationMs: 1 };
/** Décodage du son embarqué tenu en attente : `resolve` le termine. */
function decodageEnAttente(): (decode: Decode) => void {
  let resolve!: (decode: Decode) => void;
  mocks.bundled.mockReturnValueOnce(new Promise<Decode>((done) => { resolve = done; }));
  return (decode) => resolve(decode);
}
beforeEach(() => {
  appState = { isDeafened: false, connectedVoiceChannel: null };
  settingsState = { voiceChannelSounds: true, muteSoundsWhenDeafened: false };
  vi.clearAllMocks();
  mocks.play.mockReturnValue({ ready: Promise.resolve(), stop: mocks.stop });
  mocks.bundled.mockResolvedValue(DECODE);
  vi.stubGlobal("Audio", vi.fn());
  viderSonsDecodesPourTests();
  resetVoiceCues();
});
afterEach(() => vi.unstubAllGlobals());
describe("cues exclusivement natifs", () => {
  it("joue le fichier embarqué par Rust même hors appel", async () => {
    previewCue("join");
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
    expect(mocks.bundled).toHaveBeenCalledWith(expect.stringMatching(/join[\w-]*\.mp3$/));
    expect(mocks.play).toHaveBeenCalledWith("AAAA", expect.objectContaining({ gain: 0.7 }));
    expect(Audio).not.toHaveBeenCalled();
  });
  it("un fichier injouable utilise un timbre PCM natif", async () => {
    mocks.bundled.mockRejectedValueOnce(new Error("decode"));
    previewCue("poke");
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
    expect(mocks.play).toHaveBeenCalledWith("AAABAA==", expect.objectContaining({ gain: 1 }));
    expect(Audio).not.toHaveBeenCalled();
  });
  it("précharge chaque son embarqué une seule fois", async () => {
    await primeActionCues();
    expect(mocks.play).not.toHaveBeenCalled();
    const decodes = mocks.bundled.mock.calls.length;
    expect(decodes).toBe(10);
    playJoinCue();
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
    expect(mocks.bundled).toHaveBeenCalledTimes(decodes);
  });
  it("garde le retour de micro audible en sourdine", async () => {
    appState.isDeafened = true;
    settingsState.muteSoundsWhenDeafened = true;
    playMuteCue();
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
    expect(mocks.play.mock.calls[0][1].allowDeafened).toBe(true);
  });
  it("garde les arrivées choisies audibles en sourdine via Rust", async () => {
    appState.isDeafened = true;
    playJoinCue();
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
    expect(mocks.play.mock.calls[0][1].allowDeafened).toBe(true);
    expect(Audio).not.toHaveBeenCalled();
  });
  it("respecte la coupure des sons en sourdine", async () => {
    appState.isDeafened = true;
    settingsState.muteSoundsWhenDeafened = true;
    playJoinCue();
    await Promise.resolve();
    expect(mocks.play).not.toHaveBeenCalled();
    expect(mocks.bundled).not.toHaveBeenCalled();
  });
  it("un retour d'action plus récent annule un décodage encore en attente", async () => {
    const resolve = decodageEnAttente();
    playMuteCue();
    await Promise.resolve();
    playUnmuteCue();
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
    resolve(DECODE);
    await Promise.resolve();
    await Promise.resolve();
    expect(mocks.play).toHaveBeenCalledOnce();
  });
  it("le retour de kick reste audible après la fermeture de la session vocale", async () => {
    const resolve = decodageEnAttente();
    previewCue("kick");
    await vi.waitFor(() => expect(mocks.bundled).toHaveBeenCalled());
    resetVoiceCues();
    resolve(DECODE);
    await vi.waitFor(() => expect(mocks.play).toHaveBeenCalledOnce());
  });
});

describe("arrivées encore en attente de décodage", () => {
  let resolve: (decode: Decode) => void;
  beforeEach(() => {
    vi.useFakeTimers();
    appState.connectedVoiceChannel = "!vocal:hs";
    resolve = decodageEnAttente();
  });
  afterEach(() => { resetVoiceCues(); vi.useRealTimers(); });
  async function finishDecode() {
    resolve(DECODE);
    await vi.advanceTimersByTimeAsync(0);
  }
  it("une ancienne arrivée ne se met pas à jouer au réveil du contexte", async () => {
    onParticipantJoined("@narkow:hs:PC");
    await vi.advanceTimersByTimeAsync(2500);
    await finishDecode();
    expect(mocks.play).not.toHaveBeenCalled();
  });
  it("le départ du pair invalide le son d'arrivée qui attend encore", async () => {
    onParticipantJoined("@narkow:hs:PC");
    await vi.advanceTimersByTimeAsync(0);
    onParticipantLeft("@narkow:hs:PC");
    await finishDecode();
    expect(mocks.play).not.toHaveBeenCalled();
  });
  it("quitter puis revenir dans le même salon invalide les sons de l'ancien appel", async () => {
    onParticipantJoined("@narkow:hs:PC");
    await vi.advanceTimersByTimeAsync(0);
    resetVoiceCues();
    await finishDecode();
    expect(mocks.play).not.toHaveBeenCalled();
  });
  it("changer de salon invalide le son même si le nettoyage n'a pas fini", async () => {
    onParticipantJoined("@narkow:hs:PC");
    await vi.advanceTimersByTimeAsync(0);
    appState.connectedVoiceChannel = "!autre:hs";
    await finishDecode();
    expect(mocks.play).not.toHaveBeenCalled();
  });
  it("le réglage des sons est relu après le décodage", async () => {
    onParticipantJoined("@narkow:hs:PC");
    await vi.advanceTimersByTimeAsync(0);
    settingsState.voiceChannelSounds = false;
    await finishDecode();
    expect(mocks.play).not.toHaveBeenCalled();
  });
  it("une arrivée rapide conserve sa lecture musicale complète", async () => {
    onParticipantJoined("@narkow:hs:PC");
    await vi.advanceTimersByTimeAsync(0);
    await finishDecode();
    expect(mocks.play).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(3000);
    mocks.play.mock.calls[0][1].onTime(3);
    expect(mocks.stop).not.toHaveBeenCalled();
    onParticipantLeft("@narkow:hs:PC");
    mocks.play.mock.calls[0][1].onTime(3.1);
    expect(mocks.stop).toHaveBeenCalledOnce();
  });
});

describe("sons d'arrivée et de départ d'un pair", () => {
  const joues: string[] = [];
  beforeEach(() => {
    vi.useFakeTimers();
    joues.length = 0;
    remplacerLecturePourTests((cue) => joues.push(cue));
  });
  afterEach(() => {
    remplacerLecturePourTests(null);
    vi.useRealTimers();
  });

  it("téléphone de flamme, 01/10 : reconnexion, vrai départ 2 s après, retour 20 s plus tard", () => {
    const tel = "@flamme:hs:TEL";
    onParticipantJoined(tel); // 13:25:17
    expect(joues).toEqual(["join"]);
    vi.advanceTimersByTime(12_000);
    onParticipantLeft(tel); // 13:25:29 reconnexion : parti…
    onParticipantJoined(tel); // …et revenu dans la seconde : rien
    vi.advanceTimersByTime(2_000);
    onParticipantLeft(tel); // 13:25:31 : vrai départ
    vi.advanceTimersByTime(2_000);
    expect(joues).toEqual(["join", "leave"]);
    vi.advanceTimersByTime(18_000);
    onParticipantJoined(tel); // 13:25:51 : vrai retour
    expect(joues).toEqual(["join", "leave", "join"]);
  });

  it("la raison du serveur prime sur la qualité : raccrocher sonne « départ »", () => {
    // Téléphone de flamme, 01/10 : qualité passée à « perdue » au retrait de
    // sa piste, puis départ volontaire (ClientInitiated).
    const tel = "@flamme:hs:TEL";
    noteConnectionLost(tel, true);
    noteRaisonDepart(tel, false);
    onParticipantLeft(tel);
    // Vraie perte (ConnectionTimeout), même sans qualité « perdue » vue avant.
    noteRaisonDepart("@b:hs:X", true);
    onParticipantLeft("@b:hs:X");
    // Raison qui ne tranche pas : la qualité reste le repli.
    noteConnectionLost("@c:hs:Y", true);
    noteRaisonDepart("@c:hs:Y", null);
    onParticipantLeft("@c:hs:Y");
    vi.advanceTimersByTime(2_000);
    expect(joues).toEqual(["leave", "timeout", "timeout"]);
  });

  it("filtre toujours un départ annoncé deux fois, et un retour annoncé deux fois", () => {
    const pair = "@narkow:hs:PC";
    onParticipantLeft(pair);
    onParticipantLeft(pair); // même départ, annoncé en double
    vi.advanceTimersByTime(2_000);
    expect(joues).toEqual(["leave"]);
    onParticipantLeft("@b:hs:X");
    vi.advanceTimersByTime(500);
    onParticipantJoined("@b:hs:X"); // clignotement : silence
    onParticipantJoined("@b:hs:X"); // même retour, annoncé en double : silence
    vi.advanceTimersByTime(2_000);
    expect(joues).toEqual(["leave"]);
  });
});
