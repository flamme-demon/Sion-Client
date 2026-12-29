import { create } from "zustand";
import type { ChatMessage, Channel } from "../types/matrix";
import * as matrixService from "../services/matrixService";
import { demarrerMoteurRust } from "./moteurRustStore";
import { heureMessage } from "../utils/heure";
import { confirmerEcho } from "./echosMessages";
import { filtrerSuppressions, noterSuppression, reinitialiserSuppressions, sessionSuppressionActuelle, supprimerUneFois, suppressionConfirmee } from "./suppressionsMessages";

export type VerificationStep =
  | "idle"           // No verification in progress
  | "requesting"     // Sending request to other devices
  | "waiting"        // Waiting for other device to accept
  | "pret"           // Ready on both sides, QR code offered (emojis as an option)
  | "comparing"      // Emojis shown, waiting for user to confirm
  | "confirmed"      // User confirmed, waiting for other device
  | "qr-scanne"      // The other device scanned the QR code of this one, to be confirmed
  | "qr-attente"     // QR code of the other one scanned, it must confirm
  | "done"           // Verification completed
  | "cancelled"      // Verification cancelled
  | "error";         // Error occurred

export interface EmojiData {
  emoji: string;
  name: string;
}

export interface MatrixState {
  channels: Channel[];
  messages: Record<string, ChatMessage[]>;
  roomHasMore: Record<string, boolean>;
  roomLoadingHistory: Record<string, boolean>;
  connectionStatus: "disconnected" | "connecting" | "connected" | "reconnecting" | "error";
  currentUserId: string | null;
  needsVerification: boolean;
  isRestoringKeys: boolean;
  hasUndecryptableMessages: boolean;
  pinnedVersion: number;

  // E2EE bootstrap
  bootstrapStep: "idle" | "bootstrapping" | "showRecoveryKey" | "done";
  generatedRecoveryKey: string | null;
  /**
   * The encryption state of this session is known (key created, device verified
   * or not): before that, nothing tells whether a key is missing.
   */
  chiffrementLu: boolean;

  // Cross-device verification
  verificationStep: VerificationStep;
  verificationEmojis: EmojiData[];
  verificationError: string | null;
  /** `pret` step: verification QR code to show (base64 bytes). */
  verificationQr: string | null;
  /** `pret` step: this device (phone) can scan the QR code of the other one. */
  verificationScanner: boolean;

  bootstrapE2EE: (password?: string) => Promise<void>;
  dismissRecoveryKey: () => void;
  /** Subscribes the store to the core. */
  initRust: () => void;
  loadRoomHistory: (roomId: string) => Promise<void>;
  reloadAllMessages: () => void;
  restoreWithRecoveryKey: (recoveryKey: string) => Promise<void>;
  startCrossDeviceVerification: () => Promise<void>;
  confirmVerificationEmojis: () => Promise<void>;
  rejectVerificationEmojis: () => void;
  cancelVerification: () => void;
  sendMessage: (channelId: string, text: string) => Promise<void>;
  sendReply: (channelId: string, inReplyToEventId: string, text: string) => Promise<void>;
  sendFile: (channelId: string, file: File, legende?: string) => Promise<void>;
  editMessage: (channelId: string, eventId: string, newText: string) => Promise<void>;
  deleteMessage: (channelId: string, eventId: string) => Promise<void>;
  setChannels: (channels: Channel[]) => void;
  dismissVerification: () => void;
  reset: () => void;
}

async function envoyerAvecEcho(
  get: () => MatrixState,
  set: (miseAJour: (s: MatrixState) => Partial<MatrixState>) => void,
  salon: string,
  text: string,
  envoyer: (transaction: string) => Promise<{ event_id: string }>,
  cible?: string,
): Promise<void> {
  const transaction = `sion-${crypto.randomUUID()}`;
  const senderId = get().currentUserId;
  if (!senderId) throw new Error("Matrix client not initialized");
  const messages = get().messages[salon] ?? [];
  const precedent = messages.find((m) => m.senderId === senderId);
  const profil = matrixService.getRoomMemberInfo(salon, senderId);
  const reponse = cible ? messages.find((m) => m.eventId === cible) : undefined;
  const ts = Date.now();
  const echo: ChatMessage = {
    id: `~${transaction}`, transactionId: transaction, localEcho: true, sending: true,
    senderId, user: profil.displayName === senderId ? precedent?.user ?? senderId.slice(1).split(":")[0] : profil.displayName,
    avatarUrl: profil.avatarUrl ?? precedent?.avatarUrl, role: precedent?.role ?? "user",
    ts, time: heureMessage(ts), text, msgtype: "m.text",
    ...(cible ? { replyTo: { eventId: cible, senderId: reponse?.senderId, user: reponse?.user, text: reponse?.text, msgtype: reponse?.msgtype, attachmentName: reponse?.attachments?.[0]?.name } } : {}),
  };
  set((s) => ({ messages: { ...s.messages, [salon]: [...(s.messages[salon] ?? []), echo] } }));
  const debut = performance.now();
  try {
    const { event_id } = await envoyer(transaction);
    set((s) => {
      const avant = s.messages[salon];
      if (!avant) return s;
      const apres = confirmerEcho(avant, transaction, event_id);
      return avant === apres ? s : { messages: { ...s.messages, [salon]: apres } };
    });
    const duree = Math.round(performance.now() - debut);
    void import("@tauri-apps/plugin-log").then(({ info }) => info(
      `[Sion][envoi] accusé salon=${salon} événement=${event_id} après ${duree} ms`,
    )).catch(() => {});
  } catch (err) {
    // The synchronisation may confirm the sending while the HTTP answer fails.
    if (get().messages[salon]?.some((m) => !m.localEcho && m.transactionId === transaction && m.senderId === senderId)) return;
    set((s) => {
      const avant = s.messages[salon];
      if (!avant?.some((m) => m.transactionId === transaction && m.localEcho)) return s;
      return { messages: { ...s.messages, [salon]: avant.filter((m) => m.transactionId !== transaction || !m.localEcho) } };
    });
    throw err;
  }
}

const ETAT_INITIAL = {
  channels: [],
  messages: {},
  roomHasMore: {},
  roomLoadingHistory: {},
  connectionStatus: "disconnected",
  currentUserId: null,
  needsVerification: false,
  isRestoringKeys: false,
  hasUndecryptableMessages: false,
  pinnedVersion: 0,
  bootstrapStep: "idle",
  generatedRecoveryKey: null,
  chiffrementLu: false,
  verificationStep: "idle",
  verificationEmojis: [],
  verificationError: null,
  verificationQr: null,
  verificationScanner: false,
} satisfies Partial<MatrixState>;

export const useMatrixStore = create<MatrixState>((set, get) => ({
  ...ETAT_INITIAL,

  bootstrapE2EE: async (password?: string) => {
    set({ bootstrapStep: "bootstrapping" });
    try {
      const recoveryKey = await matrixService.bootstrapAll(password);
      set({ bootstrapStep: "showRecoveryKey", generatedRecoveryKey: recoveryKey, needsVerification: false });
    } catch (err) {
      console.error("[Sion] Bootstrap failed, falling back to verification banner:", err);
      set({ bootstrapStep: "idle", needsVerification: true });
    }
  },

  dismissRecoveryKey: () => {
    set({ bootstrapStep: "done", generatedRecoveryKey: null });
  },

  initRust: () => {
    void demarrerMoteurRust(set, get);
  },

  loadRoomHistory: async (roomId) => {
    const { roomLoadingHistory, roomHasMore } = get();
    const hasMoreVal = roomHasMore[roomId];
    if (roomLoadingHistory[roomId]) return;
    if (hasMoreVal !== true && hasMoreVal !== undefined) return;

    // The core loads ~30 messages, sends the read receipt, and the updated
    // thread comes back through `surMessages`.
    set((s) => ({ roomLoadingHistory: { ...s.roomLoadingHistory, [roomId]: true } }));
    try {
      const { chargerHistorique } = await import("../services/matrixCore");
      const reste = await chargerHistorique(roomId);
      set((s) => ({ roomHasMore: { ...s.roomHasMore, [roomId]: reste } }));
    } catch (err) {
      console.warn("[Sion] Historique (moteur Rust) :", err);
    } finally {
      set((s) => ({ roomLoadingHistory: { ...s.roomLoadingHistory, [roomId]: false } }));
    }
    return;
  },

  reloadAllMessages: () => {
    // The threads are decrypted and published again by themselves.
    return;
  },

  restoreWithRecoveryKey: async (recoveryKey: string) => {
    set({ isRestoringKeys: true });
    try {
      const keysRestored = await matrixService.restoreKeyBackup(recoveryKey);
      if (keysRestored > 0) {
        // Reload all room histories to get decrypted messages
        get().reloadAllMessages();
      }
      set({ needsVerification: false, isRestoringKeys: false, hasUndecryptableMessages: false });
    } catch (err) {
      console.error("[Sion] Failed to restore key backup:", err);
      set({ isRestoringKeys: false });
      throw err;
    }
  },

  startCrossDeviceVerification: async () => {
    // The steps and the emojis arrive through `surVerification`.
    const { demarrerVerification } = await import("../services/matrixCore");
    await demarrerVerification().catch((err) => set({ verificationStep: "error", verificationError: String(err) }));
    return;
  },

  confirmVerificationEmojis: async () => {
    const { confirmerEmojis } = await import("../services/matrixCore");
    await confirmerEmojis().catch((err) => set({ verificationStep: "error", verificationError: String(err) }));
    return;
  },

  rejectVerificationEmojis: () => {
    void import("../services/matrixCore").then(({ refuserEmojis }) => refuserEmojis()).catch(() => {});
    return;
  },

  cancelVerification: () => {
    void import("../services/matrixCore").then(({ annulerVerification }) => annulerVerification()).catch(() => {});
    return;
  },

  sendMessage: async (channelId, text) => {
    return envoyerAvecEcho(get, set, channelId, text, (transaction) => matrixService.sendTextMessage(channelId, text, transaction));
  },

  sendReply: async (channelId, inReplyToEventId, text) => {
    return envoyerAvecEcho(get, set, channelId, text, (transaction) => matrixService.sendReply(channelId, inReplyToEventId, text, transaction), inReplyToEventId);
  },

  sendFile: async (channelId, file, legende) => {
    try {
      await matrixService.sendFileMessage(channelId, file, legende);
    } catch (err) {
      console.error("[Sion] Failed to send file:", err);
      // The error goes up: an attachment that could not be prepared must not
      // silently disappear from the text field as if it had been sent.
      throw err;
    }
  },

  editMessage: async (channelId, eventId, newText) => {
    try {
      await matrixService.editMessage(channelId, eventId, newText);
    } catch (err) {
      console.error("[Sion] Failed to edit message:", err);
      throw err;
    }
  },

  deleteMessage: (channelId, eventId) => {
    const userId = get().currentUserId;
    return supprimerUneFois(channelId, eventId, async (scope) => {
      if (get().currentUserId !== userId) return;
      const started = performance.now();
      try {
        if (!suppressionConfirmee(channelId, eventId)) await matrixService.redactMessage(channelId, eventId);
        if (!sessionSuppressionActuelle(scope) || get().currentUserId !== userId) return;
        noterSuppression(channelId, eventId, scope);
        set((s) => ({ messages: { ...s.messages, [channelId]: filtrerSuppressions(channelId, s.messages[channelId] ?? []) } }));
        void import("@tauri-apps/plugin-log").then(({ info }) => info(
          `[Sion][suppression] confirmée salon=${channelId} événement=${eventId} après ${Math.round(performance.now() - started)} ms`,
        )).catch(() => {});
      } catch (err) {
        console.error("[Sion] Failed to delete message:", err);
        throw err;
      }
    });
  },

  setChannels: (channels) => set({ channels }),
  dismissVerification: () => set({ needsVerification: false }),
  reset: () => { reinitialiserSuppressions(); set(ETAT_INITIAL); },
}));

// Dev helper: expose matrix client + a couple of one-shot admin actions
// on `window` so issues can be worked around from DevTools.
if (typeof window !== "undefined") {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  (window as any).__SION_DEBUG__ = {
    // Snapshot of the Rust voice engine (state, participants, devices, attached
    // tracks).
    getVoiceDebug: () => {
      // Lazy import to avoid a circular dependency at module load.
      return import("../services/voiceNativeService").then(m => m.getVoiceNativeDebug());
    },
    // One-shot dump of the native voice state.
    dumpVoice: async () => {
      // eslint-disable-next-line @typescript-eslint/no-explicit-any
      const debug = await (window as any).__SION_DEBUG__.getVoiceDebug();
      console.log("[Sion] voice debug:", debug);
      return debug;
    },
  };
}
