// Room cues and action feedback use cached decoding and native output
// both in and outside calls. No fallback plays through the webview.
import { useSettingsStore } from "../stores/useSettingsStore";
import { useAppStore } from "../stores/useAppStore";
import { playNativePcm, tonePcm, type NativePlayback } from "./nativeAudioPlayback";

type Cue = "join" | "leave" | "timeout" | "poke" | "kick" | "memberKicked" | "mute" | "unmute" | "deafen" | "undeafen";
const CUES: Cue[] = ["mute", "unmute", "deafen", "undeafen", "join", "leave", "timeout", "poke", "kick", "memberKicked"];
const soundFiles = import.meta.glob("../assets/sounds/*.{ogg,mp3,wav,m4a}", {
  eager: true, query: "?url", import: "default",
}) as Record<string, string>;
function fileFor(name: string): string | null {
  for (const [path, url] of Object.entries(soundFiles)) {
    if (path.split("/").pop()?.replace(/\.[^.]+$/, "") === name) return url;
  }
  return null;
}
const FILE_VOLUME = 0.7;
const SYNTH_PEAK = 0.16;
const GATED = new Set<Cue>(["join", "leave", "timeout"]);
const ACTION_FEEDBACK = new Set<Cue>(["mute", "unmute", "deafen", "undeafen"]);
const nativePcmCache = new Map<Cue, Promise<string | null>>();
function nativePcmFor(cue: Cue): Promise<string | null> {
  const cached = nativePcmCache.get(cue);
  if (cached) return cached;
  const loading = (async () => {
    const url = fileFor(cue);
    if (!url) return null;
    try {
      const { decodeNativeSoundboardPcm } = await import("./soundboardService");
      return (await decodeNativeSoundboardPcm(url)).pcmB64;
    } catch {
      nativePcmCache.delete(cue);
      return null;
    }
  })();
  nativePcmCache.set(cue, loading);
  return loading;
}
async function logCue(message: string) {
  try { const { info } = await import("@tauri-apps/plugin-log"); await info(`[cue] ${message}`); } catch { /* outside Tauri */ }
}
let actionGeneration = 0;
const actions = new Set<NativePlayback>();
let cueGeneration = 0;
let nextCueId = 0;
const participantVersions = new Map<string, number>();
const automaticCues = new Set<NativePlayback>();
const CUE_MAX_DELAY_MS = 2000;
interface ParticipantCue { identity: string; version: number }
interface CueRequest {
  id: number;
  generation: number;
  actionGeneration: number;
  requestedAt: number;
  room: string | null;
  participant?: ParticipantCue;
}
function currentRequest(cue: Cue, request: CueRequest, checkAge: boolean): boolean {
  if (request.participant && request.generation !== cueGeneration) return false;
  const settings = useSettingsStore.getState();
  const app = useAppStore.getState();
  if (GATED.has(cue) && !settings.voiceChannelSounds) return false;
  if (ACTION_FEEDBACK.has(cue)) return request.actionGeneration === actionGeneration;
  if (settings.muteSoundsWhenDeafened && app.isDeafened) return false;
  if (request.participant) {
    if (!request.room || request.room !== app.connectedVoiceChannel) return false;
    if (participantVersions.get(request.participant.identity) !== request.participant.version) return false;
    if (checkAge && Date.now() - request.requestedAt > CUE_MAX_DELAY_MS) return false;
  }
  return true;
}
function startPlayback(cue: Cue, pcm: string, gain: number, request: CueRequest) {
  const action = ACTION_FEEDBACK.has(cue);
  if (!currentRequest(cue, request, true)) {
    void logCue(`${cue} #${request.id}: demande périmée ou annulée`);
    return;
  }
  let started = false;
  const player = playNativePcm(pcm, {
    gain,
    allowDeafened: action || !useSettingsStore.getState().muteSoundsWhenDeafened,
    onTime: (seconds) => {
      if (!currentRequest(cue, request, false)) { player.stop(); return; }
      if (!started && seconds > 0) {
        started = true;
        void logCue(`${cue} #${request.id}: lecture native confirmée, position ${Math.round(seconds * 1000)} ms, demande il y a ${Date.now() - request.requestedAt} ms`);
      }
    },
    onEnd: () => { actions.delete(player); automaticCues.delete(player); },
  });
  if (request.participant) automaticCues.add(player);
  if (action) actions.add(player);
  void player.ready.then(() => {
    if (!currentRequest(cue, request, true)) { player.stop(); return; }
    return logCue(`${cue} #${request.id}: natif prêt`);
  }).catch(() => logCue(`${cue} #${request.id}: lecture native refusée`));
}
async function playDefault(cue: Cue, request: CueRequest) {
  const pcm = await nativePcmFor(cue);
  startPlayback(cue, pcm || SYNTH[cue](), pcm ? FILE_VOLUME : 1, request);
}
function play(cue: Cue, participant?: ParticipantCue) {
  const settings = useSettingsStore.getState();
  if (GATED.has(cue) && !settings.voiceChannelSounds) return;
  const action = ACTION_FEEDBACK.has(cue);
  if (!action && settings.muteSoundsWhenDeafened && useAppStore.getState().isDeafened) return;
  if (action) {
    actionGeneration++;
    for (const player of [...actions]) player.stop();
  }
  const request: CueRequest = {
    id: ++nextCueId, generation: cueGeneration, actionGeneration,
    requestedAt: Date.now(), room: useAppStore.getState().connectedVoiceChannel,
    participant,
  };
  void logCue(`${cue} #${request.id}: demandé${participant ? ` pour ${participant.identity} dans ${request.room}` : " manuellement"}`);
  void playDefault(cue, request);
}

const SYNTH: Record<Cue, () => string> = {
  join: () => tonePcm(
    [{ freq: 659.25, start: 0, dur: 0.1 }, { freq: 987.77, start: 0.09, dur: 0.13 }], "sine", SYNTH_PEAK),
  leave: () => tonePcm(
    [{ freq: 987.77, start: 0, dur: 0.1 }, { freq: 659.25, start: 0.09, dur: 0.13 }], "sine", SYNTH_PEAK),
  timeout: () => tonePcm(
    [{ freq: 440, start: 0, dur: 0.09 }, { freq: 349.23, start: 0.1, dur: 0.09 }, { freq: 261.63, start: 0.2, dur: 0.16 }],
    "triangle", SYNTH_PEAK),
  // Attention fanfare (matches the old soundService.playPoke character).
  poke: () => tonePcm(
    [{ freq: 523.25, start: 0, dur: 0.1 }, { freq: 659.25, start: 0.09, dur: 0.1 }, { freq: 783.99, start: 0.18, dur: 0.22 }],
    "sawtooth", 0.12),
  // You got kicked — harsh descending buzz.
  kick: () => tonePcm(
    [{ freq: 392, start: 0, dur: 0.12 }, { freq: 311.13, start: 0.11, dur: 0.12 }, { freq: 196, start: 0.22, dur: 0.22 }],
    "sawtooth", 0.18),
  // Someone in your channel got kicked — short neutral two-tone (witnesses).
  memberKicked: () => tonePcm(
    [{ freq: 466.16, start: 0, dur: 0.09 }, { freq: 349.23, start: 0.1, dur: 0.14 }], "triangle", SYNTH_PEAK),
  // Local action feedback — descending = off, ascending = on (ported from the
  // old soundService dual-tones).
  mute: () => tonePcm(
    [{ freq: 480, start: 0, dur: 0.1 }, { freq: 320, start: 0.06, dur: 0.1 }], "sine", SYNTH_PEAK),
  unmute: () => tonePcm(
    [{ freq: 320, start: 0, dur: 0.1 }, { freq: 480, start: 0.06, dur: 0.1 }], "sine", SYNTH_PEAK),
  deafen: () => tonePcm(
    [{ freq: 400, start: 0, dur: 0.12 }, { freq: 250, start: 0.08, dur: 0.12 }], "sine", SYNTH_PEAK),
  undeafen: () => tonePcm(
    [{ freq: 250, start: 0, dur: 0.12 }, { freq: 400, start: 0.08, dur: 0.12 }], "sine", SYNTH_PEAK),
};

/** Peers whose connection was reported `lost` → treat their next disconnect
 *  as a timeout rather than a clean leave. Keyed by identity. */
const lostPeers = new Set<string>();

export function noteConnectionLost(identity: string, lost: boolean) {
  if (lost) lostPeers.add(identity);
  else lostPeers.delete(identity);
}

/**
 * Reason of a departure given by the server (native engine), which wins over
 * the last known connection quality: removing the track of a peer who hangs up
 * turns their quality to "lost" just before they leave, which played the
 * "connection lost" sound. `null`: the reason does not decide, the quality
 * stays the fallback. Consumed by the departure that follows.
 */
const raisonsDepart = new Map<string, boolean>();
export function noteRaisonDepart(identity: string, perdu: boolean | null) {
  if (perdu == null) raisonsDepart.delete(identity);
  else raisonsDepart.set(identity, perdu);
}

// LiveKit can fire ParticipantDisconnected twice for the same peer (most often
// after a watchdog-triggered `simulateScenario('full-reconnect')` re-emits the
// disconnect for a peer that's already gone). The first call consumes the
// `lost` flag and plays `timeout`; the second, with the flag cleared, played
// `leave` on top — hence the reported "timeout + leave" double. Dedup by
// identity within a short window so only the first cue plays.
const LEAVE_DEDUP_MS = 2500;
const recentLeaves = new Map<string, number>();

// Matrix user IDs we just saw kicked from our voice channel. Their imminent
// LiveKit disconnect must NOT also play a leave/timeout cue — the kick cue
// (kick / memberKicked) already covered the departure.
const KICK_SUPPRESS_MS = 5000;
const recentlyKicked = new Map<string, number>();

/** Record that `mxid` was just voice-kicked, so its LiveKit departure stays
 *  silent (the kick cue speaks for it). Called from the kick event handler. */
export function noteKicked(mxid: string) {
  recentlyKicked.set(mxid, Date.now());
}

// The rtc-backend identity is `@user:server` + suffix; extract the bare mxid.
function mxidOf(identity: string): string | null {
  return identity.match(/^(@[^:]+:[^:]+)/)?.[1] ?? null;
}

function wasRecentlyKicked(identity: string): boolean {
  const mxid = mxidOf(identity);
  if (!mxid) return false;
  const ts = recentlyKicked.get(mxid);
  if (ts == null) return false;
  recentlyKicked.delete(mxid);
  return Date.now() - ts < KICK_SUPPRESS_MS;
}

/** Clear tracked state — call when the local user leaves the room. */
export function resetVoiceCues() {
  cueGeneration++;
  actionGeneration++;
  for (const player of [...automaticCues, ...actions]) player.stop();
  automaticCues.clear();
  actions.clear();
  participantVersions.clear();
  lostPeers.clear();
  raisonsDepart.clear();
  recentLeaves.clear();
  recentlyKicked.clear();
  for (const timer of pendingLeaves.values()) clearTimeout(timer);
  pendingLeaves.clear();
  bouncedBack.clear();
}

/** Preload every cue. */
export async function primeActionCues(): Promise<void> {
  await Promise.all(CUES.map(async (cue) => {
    await nativePcmFor(cue);
    SYNTH[cue]();
  }));
}

/** You received a poke. Always plays (customizable), independent of the
 *  join/leave cue toggle. */
export function playPokeCue() {
  play("poke");
}

/** You were voice-kicked from a channel. */
export function playKickCue() {
  play("kick");
}

/** Someone else in your current voice channel was kicked — so witnesses know. */
export function playMemberKickedCue() {
  play("memberKicked");
}

// Local action-feedback (your own mic mute / deafen toggle). Always play,
// customizable, never silenced by deafen. Replace the old soundService beeps.
export function playMuteCue() {
  play("mute");
}
export function playUnmuteCue() {
  play("unmute");
}
export function playDeafenCue() {
  play("deafen");
}
export function playUndeafenCue() {
  play("undeafen");
}

/** Play a cue on demand (Settings preview button). Respects the enabled
 *  toggle so the preview matches what you'll actually hear. */
export function previewCue(cue: Cue) {
  play(cue);
}

// --- Reconnections must not flicker ---
//
// A peer who reconnects shows up as: track unpublished → "left" (UnknownReason)
// → "joined" → track published again, all within the same second. Announcing a
// departure AND a return would play an event that did not happen. The departure
// is therefore DELAYED by `LEAVE_GRACE_MS`: when the peer comes back within the
// window, both cues are cancelled, as if they had never been away.
const LEAVE_GRACE_MS = 1800;
const pendingLeaves = new Map<string, ReturnType<typeof setTimeout>>();
/**
 * Peers who came back within their grace window, and when. A duplicate return
 * announcement, just after, plays nothing; after `BOUNCE_DUP_MS`, the mark is
 * stale. Without a limit, it silenced the next REAL arrival, even minutes
 * later.
 */
const bouncedBack = new Map<string, number>();
const BOUNCE_DUP_MS = 3000;

/** Playback of a sound; the tests can replace it (decisions without audio). */
let jouer: (cue: Cue, participant?: ParticipantCue) => void = play;
export function remplacerLecturePourTests(f: ((cue: Cue) => void) | null): void {
  jouer = f ?? play;
}

/** Tests: forgets the embedded sounds already decoded. */
export function viderSonsDecodesPourTests(): void {
  nativePcmCache.clear();
}

/** A peer has just appeared in the list of the participants. */
export function onParticipantJoined(identity: string) {
  const version = (participantVersions.get(identity) ?? 0) + 1;
  participantVersions.set(identity, version);
  const now = Date.now();
  // Back: their next departure is a new one, not the duplicate of the previous
  // one. Otherwise, a real departure less than 2.5 s after a reconnection would
  // be swallowed.
  recentLeaves.delete(identity);
  const pending = pendingLeaves.get(identity);
  if (pending != null) {
    // Flicker: the pending departure is cancelled AND the return silenced.
    clearTimeout(pending);
    pendingLeaves.delete(identity);
    bouncedBack.set(identity, now);
    return;
  }
  // A duplicate return announcement, just after a flicker, plays nothing; an
  // older mark no longer counts.
  const rebond = bouncedBack.get(identity);
  bouncedBack.delete(identity);
  if (rebond != null && now - rebond < BOUNCE_DUP_MS) return;
  jouer("join", { identity, version });
}

export function onParticipantLeft(identity: string) {
  const now = Date.now();
  const prev = recentLeaves.get(identity);
  if (prev != null && now - prev < LEAVE_DEDUP_MS) {
    // Duplicate ParticipantDisconnected — first call already scheduled the cue.
    lostPeers.delete(identity);
    return;
  }
  if (pendingLeaves.has(identity)) return;
  const version = (participantVersions.get(identity) ?? 0) + 1;
  participantVersions.set(identity, version);
  recentLeaves.set(identity, now);
  const parQualite = lostPeers.delete(identity);
  const raison = raisonsDepart.get(identity);
  raisonsDepart.delete(identity);
  const timedOut = raison ?? parQualite;
  // A kicked peer's departure is already announced by the kick cue.
  if (wasRecentlyKicked(identity)) return;
  const timer = setTimeout(() => {
    pendingLeaves.delete(identity);
    jouer(timedOut ? "timeout" : "leave", { identity, version });
  }, LEAVE_GRACE_MS);
  pendingLeaves.set(identity, timer);
}
