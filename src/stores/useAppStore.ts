import i18n from "../i18n";
import { formatBytes } from "../utils/formatBytes";
import { create } from "zustand";
import * as voiceNativeService from "../services/voiceNativeService";
import * as matrixService from "../services/matrixService";
import { useEspacesStore } from "./useEspacesStore";
import { playMuteCue, playUnmuteCue, playDeafenCue, playUndeafenCue } from "../services/voiceChannelSounds";

// Timestamp at which the app session started. Used as a cutoff for unread
// badge computation on channels the user has never opened: historical
// messages loaded during the initial sync must not count as unread,
// otherwise channels display "99+" as soon as the client connects.
export const APP_SESSION_START_TS = Date.now();

/**
 * Serialises the mute/deafen toggles of the engine: a quick succession must not
 * start competing commands (deafening takes the engine out of its holder, a
 * simultaneous mute believes it missing, and the stop/start of the playout
 * interleaves badly). The calls run in order.
 */
let engineToggleChain: Promise<unknown> = Promise.resolve();
function chainEngineToggle(op: () => Promise<unknown>): Promise<unknown> {
  engineToggleChain = engineToggleChain.catch(() => {}).then(op);
  return engineToggleChain;
}

export interface PendingFile {
  id: string;
  file: File;
  previewUrl?: string;
  name: string;
  size: number;
  mimeType: string;
}

export type MobileView = "sidebar" | "channels" | "chat";

export interface UserContextMenuState {
  userId: string;
  userName: string;
  /** Photo known to the caller, when the room does not give it. */
  avatarUrl?: string;
  /** Room where the rights apply; otherwise, the displayed room. */
  salon?: string;
}

interface AppState {
  activeChannel: string;
  connectedVoiceChannel: string | null;
  isMuted: boolean;
  isDeafened: boolean;
  showAdmin: boolean;
  showSettings: boolean;
  showAccountPanel: boolean;
  pendingFiles: PendingFile[];
  /** Text shared by another application, to put in the text field. */
  texteRecu: string | null;
  setTexteRecu: (texte: string | null) => void;
  isDraggingOver: boolean;
  editingMessage: { eventId: string; text: string } | null;
  replyingTo: { eventId: string; senderId: string; user: string; text: string } | null;
  mobileView: MobileView;
  pendingAutoJoinVoice: string | null;
  connectingVoiceChannel: string | null;
  /**
   * Voice session lost (restarted server, network): Sion joins the room again
   * by itself (`reconnexionVocale.ts`).
   */
  reconnexionVocale: { salon: string; essai: number } | null;
  setReconnexionVocale: (r: { salon: string; essai: number } | null) => void;
  /** True while voice E2EE is struggling locally (recent MissingKey errors —
   *  i.e. we can't decrypt a peer). Best available proxy for "voice E2EE is
   *  unhealthy right now"; surfaces the manual republish-presence recovery. */
  e2eeUnhealthy: boolean;
  /**
   * Estimated difference between the local clock and the server, in minutes. 0
   * = aligned. Beyond the tolerance, the user disappears from the voice rooms
   * of the others and sees nobody there, without the slightest hint.
   */
  clockSkewMin: number;
  /**
   * Profile card of a member, opened from the thread, the members, a mention or the voice
   * room.
   */
  userContextMenu: UserContextMenuState | null;
  /** Download completion toast */
  downloadNotification: { filename: string; path: string } | null;
  /** Tracks URLs that have been downloaded to Downloads folder */
  downloadedFiles: Set<string>;

  setActiveChannel: (id: string, hasVoice: boolean) => void;
  setConnectedVoice: (id: string | null) => void;
  setConnectingVoice: (id: string | null) => void;
  disconnectVoice: () => void;
  toggleMute: (silent?: boolean) => void;
  toggleDeafen: () => void | Promise<void>;
  toggleAdmin: () => void;
  toggleSettings: () => void;
  toggleAccountPanel: () => void;
  addPendingFile: (file: File) => Promise<void> | void;
  fileError: string | null;
  /** Shows a passing error message above the text field. */
  setFileError: (message: string) => void;
  kickMessage: string | null;
  kickedFromRoom: string | null;
  dismissKick: () => void;
  lastReadMessageId: Record<string, string>;
  setLastReadMessageId: (roomId: string, messageId: string) => void;
  removePendingFile: (id: string) => void;
  setDraggingOver: (v: boolean) => void;
  setEditingMessage: (msg: { eventId: string; text: string }) => void;
  clearEditingMessage: () => void;
  setReplyingTo: (reply: { eventId: string; senderId: string; user: string; text: string }) => void;
  clearReplyingTo: () => void;
  scrollToMessageId: string | null;
  setScrollToMessageId: (id: string | null) => void;
  /**
   * Message shown in full in a window (pinned message or reply outside the
   * loaded thread, see `allerAuMessage`).
   */
  apercuMessage: string | null;
  setApercuMessage: (id: string | null) => void;
  setMobileView: (view: MobileView) => void;
  setPendingAutoJoinVoice: (roomId: string | null) => void;
  setE2EEUnhealthy: (v: boolean) => void;
  setClockSkewMin: (v: number) => void;
  openUserContextMenu: (state: UserContextMenuState) => void;
  closeUserContextMenu: () => void;
  showDownloadNotification: (filename: string, path: string) => void;
  dismissDownloadNotification: () => void;
  markAsDownloaded: (url: string) => void;
}

export const useAppStore = create<AppState>((set, get) => ({
  activeChannel: "",
  connectedVoiceChannel: null,
  isMuted: false,
  isDeafened: false,
  showAdmin: false,
  showSettings: false,
  showAccountPanel: false,
  pendingFiles: [],
  texteRecu: null,
  setTexteRecu: (texteRecu) => set({ texteRecu }),
  isDraggingOver: false,
  editingMessage: null,
  replyingTo: null,
  mobileView: "sidebar" as MobileView,
  pendingAutoJoinVoice: null,
  connectingVoiceChannel: null,
  e2eeUnhealthy: false,
  clockSkewMin: 0,
  userContextMenu: null,
  downloadNotification: null,
  downloadedFiles: new Set<string>(JSON.parse(localStorage.getItem("sion-downloaded-files") || "[]")),

  setActiveChannel: (id, _hasVoice) =>
    set(() => ({
      activeChannel: id,
      mobileView: "chat" as MobileView,
    })),
  setConnectedVoice: (id: string | null) => {
    const conserve = useEspacesStore.getState().espaceVocalConserve;
    if (conserve && conserve.vocal !== id) useEspacesStore.setState({ espaceVocalConserve: null });
    set({ connectedVoiceChannel: id });
  },
  disconnectVoice: () => {
    if (useEspacesStore.getState().espaceVocalConserve) useEspacesStore.setState({ espaceVocalConserve: null });
    set({ connectedVoiceChannel: null, isMuted: false, isDeafened: false, e2eeUnhealthy: false });
  },
  setE2EEUnhealthy: (v: boolean) => set({ e2eeUnhealthy: v }),
  setClockSkewMin: (v: number) => set({ clockSkewMin: v }),
  toggleMute: async (silent = false) => {
    const newMuted = !get().isMuted;
    console.log(`[Sion][mute] toggleMute() store: ${get().isMuted} → ${newMuted} (silent=${silent})`);
    set({ isMuted: newMuted });
    // Mirror into the call.member state event so clients in other voice
    // channels see our mute indicator. Fire-and-forget — the publish is
    // debounced and a failure is purely cosmetic for those other clients.
    matrixService.publishLocalVoiceState({ muted: newMuted });
    try {
      await chainEngineToggle(() => voiceNativeService.setVoiceNativeMuted(newMuted));
    } catch (err) {
      console.error("[Sion] Failed to toggle microphone:", err);
    }
    // `silent` is set ONLY when deafen triggers the implicit mute below (passed
    // as a literal `true`) — the deafen cue already played, so we skip the mute
    // cue to avoid a double sound. We must compare `=== true` and NOT rely on
    // truthiness: this is also wired straight to button `onClick` handlers,
    // which inject the click event as the first arg — a truthy object that
    // would otherwise swallow the cue on every manual mute/unmute.
    // The cue plays AFTER the engine action: stopping/starting the capture may
    // suspend the shared audio sink and cut a sound started right before.
    if (silent !== true) {
      if (newMuted) playMuteCue();
      else playUnmuteCue();
    }
  },
  toggleDeafen: async () => {
    const newDeafened = !get().isDeafened;
    console.log(`[Sion][deafen] toggleDeafen() store: ${get().isDeafened} → ${newDeafened}`);
    set({ isDeafened: newDeafened });
    // ORDER REQUIRED: the Rust deafen TAKES the engine out of its holder during
    // the operation. A mute sent at the same time would believe it missing and
    // give up silently (live microphone while deafened). So wait for the end of
    // the deafen before muting the microphone (Rust waits too, see
    // `wait_for_engine`: double safety).
    try {
      await chainEngineToggle(() => voiceNativeService.setVoiceNativeDeafened(newDeafened));
    } catch (err) {
      console.error("[Sion] Failed to set native deafen:", err);
    }
    matrixService.publishLocalVoiceState({ deafened: newDeafened });
    // Deafen also mutes the mic — silently, so only the deafen cue plays.
    if (newDeafened && !get().isMuted) {
      get().toggleMute(true);
    } else if (newDeafened) {
      // Safeguard: the store may believe the microphone already off while the
      // engine still publishes ("muted" displayed + live microphone: the peers
      // hear everything). Muting the engine is idempotent, so it is forced
      // without risk.
      console.log("[Sion][deafen] micro déjà marqué muté — coupure moteur forcée (idempotente)");
      chainEngineToggle(() => voiceNativeService.setVoiceNativeMuted(true)).catch((err) => {
        console.error("[Sion] Failed to force native mute on deafen:", err);
      });
    }
    // Cue AFTER the stop/start of the playout: otherwise the shared sink may
    // suspend and swallow the sound.
    if (newDeafened) playDeafenCue();
    else playUndeafenCue();
  },
  toggleAdmin: () => set((s) => ({ showAdmin: !s.showAdmin, showSettings: s.showAdmin ? s.showSettings : false })),
  toggleSettings: () => set((s) => ({ showSettings: !s.showSettings, showAdmin: s.showSettings ? s.showAdmin : false })),
  toggleAccountPanel: () => set((s) => ({ showAccountPanel: !s.showAccountPanel })),
  fileError: null,
  kickMessage: null,
  kickedFromRoom: null,
  dismissKick: () => set({ kickMessage: null, kickedFromRoom: null }),
  lastReadMessageId: JSON.parse(localStorage.getItem("sion-last-read") || "{}"),
  setLastReadMessageId: (roomId, messageId) => {
    const updated = { ...get().lastReadMessageId, [roomId]: messageId };
    set({ lastReadMessageId: updated });
    localStorage.setItem("sion-last-read", JSON.stringify(updated));
  },
  addPendingFile: async (file) => {
    // Check server upload limit
    let maxSize = 100 * 1024 * 1024;
    try {
      const { getMaxUploadSize } = await import("../services/matrixService");
      maxSize = await getMaxUploadSize();
    } catch { /* use default */ }

    if (file.size > maxSize) {
      set({ fileError: i18n.t("chat.fileTooLarge", { size: formatBytes(file.size), max: formatBytes(maxSize) }) });
      setTimeout(() => set({ fileError: null }), 5000);
      return;
    }
    const id = crypto.randomUUID();
    // Only create blob preview for small images (<5MB) to avoid mobile memory issues
    const previewUrl = file.type.startsWith("image/") && file.size < 5 * 1024 * 1024
      ? URL.createObjectURL(file) : undefined;
    set((s) => ({
      pendingFiles: [...s.pendingFiles, { id, file, previewUrl, name: file.name, size: file.size, mimeType: file.type }],
    }));
  },
  removePendingFile: (id) => {
    const pf = get().pendingFiles.find((f) => f.id === id);
    if (pf?.previewUrl) URL.revokeObjectURL(pf.previewUrl);
    set((s) => ({ pendingFiles: s.pendingFiles.filter((f) => f.id !== id) }));
  },
  setDraggingOver: (v) => set({ isDraggingOver: v }),
  setEditingMessage: (msg) => set({ editingMessage: msg }),
  clearEditingMessage: () => set({ editingMessage: null }),
  setReplyingTo: (reply) => set({ replyingTo: reply }),
  clearReplyingTo: () => set({ replyingTo: null }),
  scrollToMessageId: null,
  setScrollToMessageId: (id) => set({ scrollToMessageId: id }),
  apercuMessage: null,
  setApercuMessage: (id) => set({ apercuMessage: id }),
  setMobileView: (view) => set({ mobileView: view }),
  setPendingAutoJoinVoice: (roomId) => set({ pendingAutoJoinVoice: roomId }),
  reconnexionVocale: null,
  setReconnexionVocale: (r) => set({ reconnexionVocale: r }),
  openUserContextMenu: (s) => set({ userContextMenu: s }),
  closeUserContextMenu: () => set({ userContextMenu: null }),
  setConnectingVoice: (id) => set({ connectingVoiceChannel: id }),
  showDownloadNotification: (filename, path) => {
    set({ downloadNotification: { filename, path } });
    setTimeout(() => set({ downloadNotification: null }), 6000);
  },
  setFileError: (message) => {
    set({ fileError: message });
    setTimeout(() => set({ fileError: null }), 5000);
  },
  dismissDownloadNotification: () => set({ downloadNotification: null }),
  markAsDownloaded: (url) => set((s) => {
    const next = new Set(s.downloadedFiles);
    next.add(url);
    localStorage.setItem("sion-downloaded-files", JSON.stringify([...next]));
    return { downloadedFiles: next };
  }),
}));
