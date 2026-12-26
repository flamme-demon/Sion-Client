/**
 * Feeds the store from the `sion-matrix` core (facade `matrixCore`): rooms,
 * messages per room, pagination, verification.
 *
 * The threads arrive WHOLE at each change (the core publishes them again): the
 * new messages are found by comparing with the previous thread.
 */
import type { MatrixState } from "./useMatrixStore";
import type { Channel } from "../types/matrix";
import type { EtatConnexion, EtatVerification, FilSalon } from "../services/matrixCore";
import { fusionnerEchos } from "./echosMessages";
import { filtrerSuppressions, reinitialiserSuppressions } from "./suppressionsMessages";
import { useTranscriptStore } from "./useTranscriptStore";

type Set = (partiel: Partial<MatrixState> | ((s: MatrixState) => Partial<MatrixState>)) => void;
type Get = () => MatrixState;

let demarre = false;

/**
 * Diagnostics (dev): updates pushed by the core and time spent applying them to
 * the store, read by memoryDiagnostics every 30 s.
 */
export const mesuresRust = { fils: 0, messagesFils: 0, filsMs: 0, salons: 0, salonsMs: 0 };
/** User of the session whose startup tasks are done. */
let sessionPreparee: string | null = null;

function statut(etat: EtatConnexion): MatrixState["connectionStatus"] {
  switch (etat.etat) {
    case "connecte":
      return "connected";
    case "connexion":
      return "connecting";
    case "erreur":
      return "reconnecting";
    default:
      return "disconnected";
  }
}

/** Subscribes the store to the Rust core; does nothing when it already is. */
export async function demarrerMoteurRust(set: Set, get: Get): Promise<void> {
  if (demarre) return;
  demarre = true;
  set({ connectionStatus: "connecting" });
  const core = await import("../services/matrixCore");
  const cache = await import("../services/cacheRust");
  const { APP_SESSION_START_TS } = await import("./useAppStore");
  const { useEntreMembresStore } = await import("./useEntreMembresStore");
  const entreMembres = useEntreMembresStore.getState();

  // An answer that arrived in the synchronous cache triggers a redraw.
  cache.surChangement(() => set((s) => ({ pinnedVersion: s.pinnedVersion + 1 })));

  const appliquerEtat = (etat: EtatConnexion) => {
    set({
      connectionStatus: statut(etat),
      ...(etat.etat === "connecte" ? { currentUserId: etat.utilisateur } : {}),
    });
    if (etat.etat === "connecte" && sessionPreparee !== etat.utilisateur) {
      sessionPreparee = etat.utilisateur;
      void preparerSession(set, get);
    }
    if (etat.etat === "deconnecte") {
      reinitialiserSuppressions();
      sessionPreparee = null;
      cache.vider();
      entreMembres.vider();
      useTranscriptStore.getState().vider();
      set({ channels: [], messages: {}, roomHasMore: {}, roomLoadingHistory: {} });
    }
  };

  const appliquerSalons = (tous: Channel[], premier: boolean) => {
    const t0 = performance.now();
    // The private room of a transcribed meeting is read in "Transcription",
    // never among the rooms.
    const liste = tous.filter((c) => !c.isTranscript);
    useTranscriptStore.getState().definirReunions(tous
      .flatMap((c) => c.isTranscript && c.transcriptParent && c.membership !== "invite"
        ? [{ salon: c.id, parent: c.transcriptParent, creeLe: c.createdAt }] : [])
      .sort((a, b) => b.creeLe - a.creeLe));
    cache.definirSalons(liste);
    set({ channels: liste });
    if (premier || liste.length > 0) selectionnerSalonParDefaut(liste);
    mesuresRust.salons += 1;
    mesuresRust.salonsMs += performance.now() - t0;
  };

  const appliquerFil = (fil: FilSalon, initial: boolean) => {
    fil = { ...fil, messages: filtrerSuppressions(fil.salon, fil.messages) };
    const t0 = performance.now();
    mesuresRust.fils += 1;
    mesuresRust.messagesFils += fil.messages.length;
    const avant = get().messages[fil.salon] ?? [];
    if (!initial) {
      sonnerNouveaux(fil, avant, get, APP_SESSION_START_TS);
      notifierNouveaux(fil, avant, get, APP_SESSION_START_TS);
    }
    const epinglesChanges = cache.definirEpingles(fil.salon, fil.epingles);
    for (const echo of avant.filter((m) => m.localEcho)) {
      if (fil.messages.some((m) => m.senderId === echo.senderId
        && ((m.transactionId && m.transactionId === echo.transactionId) || m.eventId === echo.eventId))) {
        const duree = Date.now() - (echo.ts ?? Date.now());
        void import("@tauri-apps/plugin-log").then(({ info }) => info(
          `[Sion][envoi] retour synchro salon=${fil.salon} après ${duree} ms`,
        )).catch(() => {});
      }
    }
    const fusionne = conserverInchanges(avant, fusionnerEchos(avant, fil.messages));
    set((s) => {
      const messages = { ...s.messages, [fil.salon]: fusionne };
      return {
        messages,
        roomHasMore: { ...s.roomHasMore, [fil.salon]: fil.aPlus },
        hasUndecryptableMessages: Object.values(messages).some((m) => m.some((x) => x.msgtype === "m.encrypted")),
        ...(epinglesChanges ? { pinnedVersion: s.pinnedVersion + 1 } : {}),
      };
    });
    mesuresRust.filsMs += performance.now() - t0;
  };

  const appliquerVerification = (v: EtatVerification) => {
    set({
      verificationStep: v.etape,
      verificationEmojis: v.emojis,
      verificationError: v.erreur ?? null,
      verificationQr: v.qr ?? null,
      verificationScanner: v.scanner ?? false,
      ...(v.etape === "done" ? { needsVerification: false } : {}),
    });
  };

  await core.surEtat(appliquerEtat);
  await core.surSalons((l) => appliquerSalons(l, false));
  await core.surMessages((f) => appliquerFil(f, false));
  await core.surVerification(appliquerVerification);
  // Events specific to Sion (removal from a voice room, meeting transcription),
  // relayed by the core.
  await core.surEvenementsSion((ev) => {
    void import("../services/evenementsSion").then(({ traiterEvenementSion }) =>
      traiterEvenementSion(
        { salon: ev.salon, type: ev.type, sender: ev.sender, ts: ev.ts, content: ev.content, id: ev.eventId },
        contexteSionRust(get, core, cache),
      ),
    ).catch(() => {});
  });
  await core.surFrappes(entreMembres.definirFrappe);
  await core.surLectures(entreMembres.definirLectures);

  // State at the time of the subscription.
  appliquerEtat(await core.etatConnexion());
  appliquerSalons(await core.salons().catch(() => []), true);
  for (const fil of await core.fils().catch(() => [])) appliquerFil(fil, true);
  appliquerVerification(await core.verification().catch(() => ({ etape: "idle" as const, emojis: [] })));
  for (const l of await core.lectures().catch(() => [])) entreMembres.definirLectures(l);
}

/**
 * The core publishes the WHOLE thread again at each change, as new objects:
 * each message would be redrawn (`Message` is memoised by identity), a freeze
 * of 400 to 600 ms when a single message arrives. A message identical to the
 * previous one therefore keeps its object, and an identical thread keeps its
 * array.
 */
export function conserverInchanges<T extends { id: number | string }>(avant: T[], apres: T[]): T[] {
  if (avant.length === 0) return apres;
  const parId = new Map(avant.map((m) => [m.id, m]));
  let identique = avant.length === apres.length;
  const fusion = apres.map((m, i) => {
    const ancien = parId.get(m.id);
    const garde = ancien !== undefined && JSON.stringify(ancien) === JSON.stringify(m) ? ancien : m;
    if (garde !== avant[i]) identique = false;
    return garde;
  });
  return identique ? avant : fusion;
}

/** Chooses the opening room, once. */
export async function selectionnerSalonParDefaut(channels: Channel[]): Promise<void> {
  if (channels.length === 0) return;
  const [{ useAppStore }, { useSettingsStore }, { salonsDansEspace }, { useEspacesStore }] = await Promise.all([
    import("./useAppStore"), import("./useSettingsStore"), import("../utils/espaces"), import("./useEspacesStore"),
  ]);
  const app = useAppStore.getState();
  if (app.activeChannel) return;
  const { defaultChannel, autoJoinVoice } = useSettingsStore.getState();
  const espaces = useEspacesStore.getState();
  const visibles = salonsDansEspace(channels, espaces.espaceActif, espaces.hierarchies);
  const defaut = channels.find((c) => c.id === defaultChannel && !c.isSpace && !c.isSoundboard && c.membership !== "invite");
  const choisi = defaut || visibles.find((c) => !c.hasVoice) || visibles[0];
  if (!choisi) return;
  // The startup setting is global: an external space viewed before closing must
  // not hide the voice room chosen in another team.
  if (defaut && !visibles.some((c) => c.id === defaut.id)) {
    const parent = channels.find((c) => c.isSpace && c.membership !== "invite"
      && salonsDansEspace(channels, c.id, espaces.hierarchies).some((s) => s.id === defaut.id));
    espaces.choisir(parent?.id ?? null);
  }
  const vue = app.mobileView;
  app.setActiveChannel(choisi.id, choisi.hasVoice);
  app.setMobileView(vue);
  // Automatic voice entry: only marks the intent, App.tsx does the real join.
  if (autoJoinVoice && choisi.hasVoice && !app.connectedVoiceChannel) app.setPendingAutoJoinVoice(choisi.id);
}

/**
 * Beyond this, a burst (return of the connection) only notifies its last
 * messages: not thirty bubbles at once.
 */
const NOTIFICATIONS_PAR_FIL = 3;

/**
 * System notifications of the new messages from others, following the setting
 * (direct messages, mentions, replies…) and only when Sion is not in the
 * foreground.
 */
function notifierNouveaux(fil: FilSalon, avant: { id: number | string }[], get: Get, debutSession: number): void {
  const connus = new Set(avant.map((m) => m.id));
  const moi = get().currentUserId;
  const nouveaux = fil.messages.filter(
    (m) => !connus.has(m.id) && (m.ts ?? 0) > debutSession && m.senderId && m.senderId !== moi,
  );
  if (nouveaux.length === 0) return;
  void Promise.all([
    import("../services/notificationsMessages"),
    import("../services/adminCommandService"),
    import("./useAppStore"),
    import("./useSettingsStore"),
    import("./useAuthStore"),
  ]).then(([notif, { findAdminRoom }, { useAppStore }, { useSettingsStore }, { useAuthStore }]) => {
    // Administration room and bot: answers to commands, never messages to
    // notify.
    if (fil.salon === findAdminRoom()) return;
    const robot = moi ? `@conduit:${moi.split(":")[1] ?? ""}` : "";
    const salon = get().channels.find((c) => c.id === fil.salon);
    const mode = useSettingsStore.getState().notificationMode;
    const salonVocal = useAppStore.getState().connectedVoiceChannel === fil.salon;
    const nomAffiche = useAuthStore.getState().credentials?.displayName;
    for (const m of nouveaux.slice(-NOTIFICATIONS_PAR_FIL)) {
      if (m.senderId === robot) continue;
      const poke = m.msgtype === "m.poke";
      const nature = {
        poke,
        mp: !!salon?.isDM,
        mention: notif.estMention(m.text, m.formattedBody, moi, nomAffiche),
        reponseAMoi: !!moi && m.replyTo?.senderId === moi,
        salonVocal,
      };
      if (!notif.doitNotifier(nature, mode)) continue;
      // Someone in front of Sion already sees it. Logged in both cases, to know
      // why a notification was sent or not.
      const presence = notif.etatPresence();
      void import("@tauri-apps/plugin-log")
        .then(({ info }) => info(
          `[Sion][notif] ${presence.present ? "non envoyée (utilisateur présent)" : "envoyée"} : ${m.eventId} de ${m.senderId} (mp=${nature.mp}, mention=${nature.mention}, réponse=${nature.reponseAMoi}, poke=${poke}) ; fenêtre quittée=${presence.quittee}`,
        ))
        .catch(() => {});
      if (presence.present) continue;
      void notif.envoyerNotification({
        titre: poke ? `👉 ${m.user}` : m.user,
        corps: poke ? "Poke!" : m.text || "📎",
        salon: fil.salon,
        evenement: m.eventId,
      });
    }
  });
}

/**
 * Reception sound for the new messages from others (poke: fanfare), in the open
 * room, the voice room or a direct message.
 */
function sonnerNouveaux(fil: FilSalon, avant: { id: number | string }[], get: Get, debutSession: number): void {
  const connus = new Set(avant.map((m) => m.id));
  const moi = get().currentUserId;
  const nouveaux = fil.messages.filter(
    (m) => !connus.has(m.id) && (m.ts ?? 0) > debutSession && m.senderId && m.senderId !== moi && !m.senderId.includes("conduit"),
  );
  if (nouveaux.length === 0) return;
  void Promise.all([import("./useAppStore"), import("../services/soundService"), import("../services/voiceChannelSounds")]).then(
    ([{ useAppStore }, { playMessageReceived }, { playPokeCue }]) => {
      const app = useAppStore.getState();
      const salon = get().channels.find((c) => c.id === fil.salon);
      if (app.activeChannel !== fil.salon && app.connectedVoiceChannel !== fil.salon && !salon?.isDM) return;
      if (nouveaux.some((m) => m.msgtype === "m.poke")) playPokeCue();
      else playMessageReceived();
    },
  );
}

/**
 * What is known of the session and of the members, for `evenementsSion.ts`. The
 * level of a sender comes from the details of the room, loaded again when they
 * are not cached: a removal is only accepted from a moderator, so a reliable
 * answer is needed.
 */
export function contexteSionRust(
  get: Get,
  core: typeof import("../services/matrixCore"),
  cache: typeof import("../services/cacheRust"),
): import("../services/evenementsSion").ContexteSion {
  const membre = (salon: string, utilisateur: string) =>
    cache.detailsSalon(salon)?.membres.find((m) => m.userId === utilisateur);
  return {
    moi: () => get().currentUserId,
    niveau: async (salon, utilisateur) => {
      const enCache = membre(salon, utilisateur);
      if (enCache) return enCache.powerLevel;
      const details = await core.detailsSalon(salon).catch(() => null);
      return details?.membres.find((m) => m.userId === utilisateur)?.powerLevel ?? 0;
    },
    nom: (salon, utilisateur) => membre(salon, utilisateur)?.displayName || undefined,
  };
}

const RELEVE_HORLOGE_MS = 10 * 60_000;
let suiviHorloge: ReturnType<typeof setInterval> | null = null;

/** The core probes the server clock while syncing: read the result shortly
 *  after sign-in, then as often as it measures again. */
async function suivreHorloge(get: Get): Promise<void> {
  const [{ ecartHorloge }, { useAppStore }] = await Promise.all([import("../services/matrixCore"), import("./useAppStore")]);
  const relever = () => {
    if (get().connectionStatus === "disconnected") return;
    void ecartHorloge().then((minutes) => {
      if (useAppStore.getState().clockSkewMin !== minutes) useAppStore.getState().setClockSkewMin(minutes);
    }).catch(() => {});
  };
  setTimeout(relever, 15_000);
  if (suiviHorloge) clearInterval(suiviHorloge);
  suiviHorloge = setInterval(relever, RELEVE_HORLOGE_MS);
}

/** Tasks at the start of a session. */
async function preparerSession(set: Set, get: Get): Promise<void> {
  const service = await import("../services/matrixService");
  // Version of this client, device name (announced to the administrators).
  void service.refreshDeviceVersionLabel();
  void import("./useEntreMembresStore").then((m) => m.rafraichirIgnores()).catch(() => {});
  void service.ouvrirDroitAnnonceVersion().finally(() => void service.publishClientVersion());

  // Clock difference measured by the core, shown on the profile card.
  void suivreHorloge(get);

  // The local name (emojis included) wins over that of the server.
  const { useAuthStore, getCachedLoginPassword, clearCachedLoginPassword, consommerVerificationApresConnexion } = await import("./useAuthStore");
  const creds = useAuthStore.getState().credentials;
  // Only for the connected account: never the name of another session.
  if (creds?.displayName && creds.displayName !== creds.userId && creds.userId === get().currentUserId) {
    const surServeur = await service.fetchDisplayName(creds.userId).catch(() => null);
    if (surServeur !== creds.displayName) service.setDisplayName(creds.displayName).catch(() => {});
  }

  // Encryption: a NEW account is bootstrapped (the core refuses when the
  // account already has an identity); otherwise, this device must be verified.
  if (await service.checkNeedsBootstrap()) {
    const motDePasse = getCachedLoginPassword() || undefined;
    clearCachedLoginPassword();
    await get().bootstrapE2EE(motDePasse);
    set({ chiffrementLu: true });
    return;
  }
  clearCachedLoginPassword();
  if (!(await service.checkDeviceVerified())) {
    set({ needsVerification: true, chiffrementLu: true });
    if (consommerVerificationApresConnexion()) void get().startCrossDeviceVerification();
  } else {
    set({ chiffrementLu: true });
    await service.tryAutoRestoreKeyBackup().catch(() => 0);
  }
}
