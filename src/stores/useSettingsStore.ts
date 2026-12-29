import { create } from "zustand";
import { persist } from "zustand/middleware";
import { DEFAULT_CAMERA_EFFECTS, type CameraEffects } from "../types/cameraEffects";

export type ChannelSortMode = "created" | "name" | "activity";
export type SidebarView = "channels" | "dm";
export type AudioQualityPreset = "voice" | "voiceHD" | "musicStereo";
/**
 * Codec of the screen share track (`screenshare_publish_options`). `auto` =
 * best codec everyone can decode, hardware first.
 */
export type NotificationMode = "all" | "mentions" | "minimal";

// join/leave/timeout are gated by the `voiceChannelSounds` toggle; poke/kick/
// memberKicked are user-event notifications that always play; mute/unmute/
// deafen/undeafen are local action-feedback (always play, never silenced by
// deafen). All are customizable.
export type VoiceCue =
  | "join" | "leave" | "timeout"
  | "poke" | "kick" | "memberKicked"
  | "mute" | "unmute" | "deafen" | "undeafen";

/** A custom voice-channel cue sound: a picked file, trimmed to [start,end]
 *  seconds, played at `gain`. null = use the bundled default. */
export interface VoiceSoundCfg {
  path: string;
  start: number;
  end: number;
  gain: number;
}

const EMPTY_VOICE_SOUNDS: Record<VoiceCue, VoiceSoundCfg | null> = {
  join: null,
  leave: null,
  timeout: null,
  poke: null,
  kick: null,
  memberKicked: null,
  mute: null,
  unmute: null,
  deafen: null,
  undeafen: null,
};

/**
 * Migration of the historical Zustand snapshots (versions 0 and 1).
 *
 * `persist` only merges the first level of the state: when a new sound is
 * added, an old `voiceSounds` object would therefore entirely overwrite the
 * default values. The migration keeps all the known preferences and completes
 * the missing cues, without touching the custom paths still valid on disk.
 * Version 2 removes the favourites of the soundboard and moves their former
 * view to TOP, keeping the counters.
 */
export function migrateSettingsState(persistedState: unknown): Partial<SettingsState> {
  if (!persistedState || typeof persistedState !== "object" || Array.isArray(persistedState)) {
    return {};
  }
  const state = { ...persistedState } as Partial<SettingsState> & { soundboardFavorites?: unknown };
  delete state.soundboardFavorites;
  if ((state.soundboardView as { mode?: unknown } | undefined)?.mode === "favorites") {
    state.soundboardView = { mode: "top", category: null };
  }
  const voiceSounds = state.voiceSounds && typeof state.voiceSounds === "object"
    ? state.voiceSounds
    : {};
  return {
    ...state,
    voiceSounds: { ...EMPTY_VOICE_SOUNDS, ...voiceSounds },
  };
}

/** Listening of a person in a voice room, set for the user only. */
export interface ReglageEcoute {
  /** 0 to 2 (200 %). */
  volume: number;
  /** Sound off, volume kept to restore it. */
  coupe: boolean;
}

interface SettingsState {
  /** Listening set per person (Matrix identifier), missing = 100 %. */
  volumesParticipants: Record<string, ReglageEcoute>;
  setVolumeParticipant: (utilisateur: string, reglage: ReglageEcoute) => void;
  mutedSpeakAlert: boolean;
  joinMuted: boolean;
  micThreshold: number;
  notificationMode: NotificationMode;
  channelSort: ChannelSortMode;
  sidebarView: SidebarView;
  echoCancellation: boolean;
  autoGainControl: boolean;
  /** Rust RNNoise (`nnnoiseless` port) in the native WebRTC capture APM. */
  aiNoiseSuppression: boolean;
  /** Dry/wet mix for RNNoise (0.0 = full passthrough, 1.0 = full denoise).
   *  RNNoise is causal (0 lookahead) so any mix value is artifact-free — the
   *  slider is a genuine intensity knob. */
  aiNoiseSuppressionMix: number;
  audioQuality: AudioQualityPreset;
  linkPreviews: boolean;
  nativeAudioInputDevice: string;
  nativeAudioOutputDevice: string;
  setNativeAudioInputDevice: (id: string) => void;
  setNativeAudioOutputDevice: (id: string) => void;
  /**
   * Also offers the alphas, betas and release candidates (off by default).
   * Turning it off never downgrades Sion.
   */
  experimentalUpdates: boolean;
  setExperimentalUpdates: (value: boolean) => void;
  cameraDeviceId: string;
  setCameraDeviceId: (id: string) => void;
  cameraEffects: CameraEffects;
  setCameraEffects: (effects: CameraEffects) => void;
  defaultChannel: string;
  autoJoinVoice: boolean;
  enableGifs: boolean;
  language: string;
  soundboardEnabled: boolean;
  soundboardVolume: number;
  /**
   * Memeboard on: once off, the received memes no longer show and those on the
   * screen leave. Independent of the soundboard.
   */
  memeboardEnabled: boolean;
  /** Volume of the soundtrack of the memes, from 0 to 1. */
  memeboardVolume: number;
  /** Number of plays per meme for the personal TOP ranking. */
  memeboardPlayCounts: Record<string, number>;
  /** Filter remembered when the panel closes. */
  memeboardView: "all" | "top";
  memeboardCategory: string | null;
  /**
   * Phone on mobile data: show the video of the received screen shares. False by
   * default: hidden (the sound goes on), a button shows it.
   */
  partagesVideoReseauMobile: boolean;
  /** Play short join/leave/timeout cues when a member enters or leaves the
   *  voice channel the local user is currently in (TeamSpeak-style). */
  voiceChannelSounds: boolean;
  /** When true, all voice/event cues (join/leave/timeout/poke/kick/…) are
   *  silenced while the local user is deafened. Off by default: most users
   *  like still hearing who joins even while deafened. */
  muteSoundsWhenDeafened: boolean;
  /** Optional custom sound (trimmed + gain) per cue, overriding the bundled
   *  default. null = use the bundled default. */
  voiceSounds: Record<VoiceCue, VoiceSoundCfg | null>;
  /** Remember whether the soundboard panel was open when the app was last
   *  closed, so we can reopen it automatically on relaunch. Written by the
   *  dock store (`useLayoutStore`) whenever the soundboard panel opens or
   *  closes; read at startup in App.tsx. */
  soundboardOpenAtLaunch: boolean;
  /** Soundboard category paths the local user has hidden from their view.
   *  A hidden category keeps its entry in the left tree (with a striked-
   *  through look) but removes all its sounds from the grid. Purely local
   *  / cosmetic — doesn't affect other users or the server. Store paths
   *  like "Films/Kamelott", so hiding a parent also hides its children. */
  hiddenCategories: string[];
  /** Play count per soundboard sound (eventId → times played), for the "Top". */
  soundboardPlayCounts: Record<string, number>;
  /** Last active soundboard view (filter + category), restored on reopen. */
  soundboardView: { mode: "all" | "top"; category: string | null };

  setMutedSpeakAlert: (v: boolean) => void;
  setJoinMuted: (v: boolean) => void;
  setMicThreshold: (v: number) => void;
  setChannelSort: (sort: ChannelSortMode) => void;
  setSidebarView: (view: SidebarView) => void;
  setAudioQuality: (v: AudioQualityPreset) => void;
  setLinkPreviews: (v: boolean) => void;
  setDefaultChannel: (v: string) => void;
  setAutoJoinVoice: (v: boolean) => void;
  setEnableGifs: (v: boolean) => void;
  setSoundboardEnabled: (v: boolean) => void;
  setSoundboardVolume: (v: number) => void;
  setMemeboardEnabled: (v: boolean) => void;
  setMemeboardVolume: (v: number) => void;
  setPartagesVideoReseauMobile: (v: boolean) => void;
  setVoiceChannelSounds: (v: boolean) => void;
  setMuteSoundsWhenDeafened: (v: boolean) => void;
  setSoundboardOpenAtLaunch: (v: boolean) => void;
  toggleCategoryHidden: (categoryPath: string) => void;
  incrementSoundboardPlay: (eventId: string) => void;
  setSoundboardView: (v: { mode: "all" | "top"; category: string | null }) => void;
  incrementMemeboardPlay: (eventId: string) => void;
  setMemeboardView: (v: "all" | "top") => void;
  setMemeboardCategory: (v: string | null) => void;
  setNotificationMode: (v: NotificationMode) => void;
  setLanguage: (v: string) => void;
}

/** Settings that name a room, a person or a message of the account. */
const REGLAGES_DU_COMPTE = {
  volumesParticipants: {},
  defaultChannel: "",
  autoJoinVoice: false,
  memeboardPlayCounts: {},
  memeboardView: "all",
  memeboardCategory: null,
  hiddenCategories: [],
  soundboardPlayCounts: {},
  soundboardView: { mode: "all", category: null },
} satisfies Partial<SettingsState>;

/**
 * Account left: its settings do not go to the next one, those of the phone
 * stay.
 */
export function oublierReglagesDuCompte() {
  useSettingsStore.setState(REGLAGES_DU_COMPTE);
}

export const useSettingsStore = create<SettingsState>()(
  persist(
    (set) => ({
      mutedSpeakAlert: true,
      joinMuted: false,
      micThreshold: 0.015,
      channelSort: "created",
      sidebarView: "channels",
      echoCancellation: true,
      autoGainControl: true,
      aiNoiseSuppression: true,
      aiNoiseSuppressionMix: 1.0,
      audioQuality: "voiceHD",
      linkPreviews: true,
      nativeAudioInputDevice: "",
      nativeAudioOutputDevice: "",
      setNativeAudioInputDevice: (id) => set({ nativeAudioInputDevice: id }),
      setNativeAudioOutputDevice: (id) => set({ nativeAudioOutputDevice: id }),
      experimentalUpdates: false,
      setExperimentalUpdates: (value) => set({ experimentalUpdates: value }),
      cameraDeviceId: "",
      setCameraDeviceId: (id) => set({ cameraDeviceId: id }),
      cameraEffects: DEFAULT_CAMERA_EFFECTS,
      setCameraEffects: (effects) => set({ cameraEffects: effects }),
      defaultChannel: "",
      autoJoinVoice: false,
      enableGifs: false,
      language: "",
      soundboardEnabled: true,
      soundboardVolume: 0.2,
      memeboardEnabled: true,
      memeboardVolume: 0.5,
      memeboardPlayCounts: {},
      memeboardView: "all",
      memeboardCategory: null,
      partagesVideoReseauMobile: false,
      voiceChannelSounds: true,
      muteSoundsWhenDeafened: false,
      voiceSounds: { ...EMPTY_VOICE_SOUNDS },
      soundboardOpenAtLaunch: false,
      hiddenCategories: [],
      soundboardPlayCounts: {},
      soundboardView: { mode: "all", category: null },
      notificationMode: "mentions" as NotificationMode,
      volumesParticipants: {},

      setMutedSpeakAlert: (v) => set({ mutedSpeakAlert: v }),
      setJoinMuted: (v) => set({ joinMuted: v }),
      setMicThreshold: (v) => set({ micThreshold: v }),
      setChannelSort: (sort) => set({ channelSort: sort }),
      setSidebarView: (view) => set({ sidebarView: view }),
      setAudioQuality: (v) => set({ audioQuality: v }),
      setLinkPreviews: (v) => set({ linkPreviews: v }),
      setDefaultChannel: (v) => set({ defaultChannel: v }),
      setAutoJoinVoice: (v) => set({ autoJoinVoice: v }),
      setEnableGifs: (v) => set({ enableGifs: v }),
      setVoiceChannelSounds: (v) => set({ voiceChannelSounds: v }),
      setMuteSoundsWhenDeafened: (v) => set({ muteSoundsWhenDeafened: v }),
      setSoundboardEnabled: (v) => set({ soundboardEnabled: v }),
      setMemeboardEnabled: (v) => {
        set({ memeboardEnabled: v });
        // Turned off in the middle of a meme: those on the screen must leave
        // too.
        if (!v) import("../services/memeboardService").then(({ arreterMemes }) => arreterMemes()).catch(() => {});
      },
      setPartagesVideoReseauMobile: (v) => set({ partagesVideoReseauMobile: v }),
      setMemeboardVolume: (v) => set({ memeboardVolume: Number.isFinite(v) ? Math.max(0, Math.min(1, v)) : 0.5 }),
      setSoundboardVolume: (v) => {
        set({ soundboardVolume: v });
        import("../services/soundboardService").then(({ setPlaybackVolume }) => setPlaybackVolume(v));
      },
      setSoundboardOpenAtLaunch: (v) => set({ soundboardOpenAtLaunch: v }),
      toggleCategoryHidden: (path) => set((s) => {
        const next = s.hiddenCategories.includes(path)
          ? s.hiddenCategories.filter((p) => p !== path)
          : [...s.hiddenCategories, path];
        return { hiddenCategories: next };
      }),
      incrementSoundboardPlay: (eventId) => set((s) => ({
        soundboardPlayCounts: { ...s.soundboardPlayCounts, [eventId]: (s.soundboardPlayCounts[eventId] || 0) + 1 },
      })),
      setSoundboardView: (v) => set({ soundboardView: v }),
      incrementMemeboardPlay: (eventId) => set((s) => ({
        memeboardPlayCounts: { ...s.memeboardPlayCounts, [eventId]: (s.memeboardPlayCounts[eventId] || 0) + 1 },
      })),
      setMemeboardView: (v) => set({ memeboardView: v }),
      setMemeboardCategory: (v) => set({ memeboardCategory: v }),
      setLanguage: (v) => {
        set({ language: v });
        // Empty v = "System": detect again from the browser (the default of the
        // app stays French when the locale is not recognised).
        const target = v || navigator.language?.slice(0, 2) || "fr";
        import("i18next").then((i18n) => i18n.default.changeLanguage(target));
      },
      setVolumeParticipant: (utilisateur, reglage) => {
        set((st) => {
          const volumes = { ...st.volumesParticipants };
          // Back to normal: nothing to keep.
          if (!reglage.coupe && reglage.volume === 1) delete volumes[utilisateur];
          else volumes[utilisateur] = reglage;
          return { volumesParticipants: volumes };
        });
        void import("../services/volumesParticipants").then((m) => m.appliquerVolume(utilisateur, reglage));
      },
      setNotificationMode: (v) => set({ notificationMode: v }),
    }),
    {
      name: "sion-settings",
      version: 2,
      migrate: (persistedState) => migrateSettingsState(persistedState),
    },
  ),
);
