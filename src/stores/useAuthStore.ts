import { create } from "zustand";
import i18n from "../i18n";
import type { AuthCredentials } from "../types/auth";
import * as matrixService from "../services/matrixService";
import { useAdminStore } from "./useAdminStore";
import { useBienvenueStore } from "./useBienvenueStore";
import { useRecentEmojisStore } from "./useRecentEmojisStore";
import { oublierReglagesDuCompte } from "./useSettingsStore";
import { viderCachesRendusMessages } from "../utils/cacheRendusMessages";
import { codeErreur, nomServeur, phraseErreur, type DemandeCompte } from "../services/entree";

/**
 * Only the identifiers of the interface, without a token (it stays in the
 * core), never copied out of the webview.
 */
const STORAGE_KEY_RUST = "sion_auth_credentials_rust";
const cleStockage = () => (STORAGE_KEY_RUST);

// Module-level password cache for UIA callback during cross-signing bootstrap
// NEVER persisted — only kept in memory during the login flow
let cachedLoginPassword: string | null = null;
export function getCachedLoginPassword(): string | null { return cachedLoginPassword; }
export function clearCachedLoginPassword(): void { cachedLoginPassword = null; }

// Sign-out in progress (call left, push removed, then session closed): a new
// sign-in waits for it, or this closing would fall on it.
let deconnexionEnCours: Promise<void> = Promise.resolve();

// Sign-in with the QR code of another device: the verification starts by itself
// as soon as the core knows that the device is not verified.
let verificationApresConnexion = false;
export function consommerVerificationApresConnexion(): boolean {
  const v = verificationApresConnexion;
  verificationApresConnexion = false;
  return v;
}

interface AuthState {
  credentials: AuthCredentials | null;
  isLoading: boolean;
  error: string | null;
  recoveryKey: string | null; // Temporary, NOT persisted
  /** Account waiting for the approval of an admin. */
  isSuspended: boolean;
  /** This account has just been created here: the waiting screen says so. */
  compteCree: boolean;
  /**
   * The keyring of the system did not return the session (locked, not ready
   * yet). It is intact: offer to try again rather than to sign in again, which
   * would create a new device.
   */
  keyringUnavailable: boolean;

  login: (homeserver: string, username: string, password: string) => Promise<void>;
  /**
   * Sign-in with the token read in the QR code of another device of the account
   * (connexionQr.ts).
   */
  loginJeton: (homeserver: string, jeton: string) => Promise<void>;
  register: (homeserver: string, demande: DemandeCompte) => Promise<void>;
  /** Enters through the page of the server, or of a provider. */
  entrerParNavigateur: (homeserver: string, fournisseur: { id?: string } | null, creer: boolean) => Promise<void>;
  checkSuspendedStatus: () => Promise<void>;
  restoreSession: () => Promise<void>;
  logout: () => void;
  updateCredentials: (partial: Partial<AuthCredentials>) => void;
  setRecoveryKey: (key: string) => void;
  clearError: () => void;
}

function saveCredentials(credentials: AuthCredentials) {
  localStorage.setItem(cleStockage(), JSON.stringify(credentials));
}

function loadCredentials(): AuthCredentials | null {
  try {
    const raw = localStorage.getItem(cleStockage());
    if (!raw) return null;
    return JSON.parse(raw) as AuthCredentials;
  } catch {
    return null;
  }
}

function clearCredentials() {
  localStorage.removeItem(cleStockage());
}

/**
 * Identifiers of the interface once the core is connected (after signing in,
 * signing up or resuming). The token stays in the core.
 */
async function identifiantsRust(homeserver: string | undefined, precedents: Partial<AuthCredentials> | null): Promise<AuthCredentials | null> {
  const { etatConnexion } = await import("../services/matrixCore");
  const etat = await etatConnexion();
  // Offline when resuming: the session is kept, start from the last known
  // identifiers.
  const userId = etat.etat === "connecte" ? etat.utilisateur : precedents?.userId;
  if (!userId) return null;
  // Identifiers of ANOTHER account are useless here, and their display name
  // would end up pushed onto this one.
  if (precedents?.userId && precedents.userId !== userId) precedents = null;
  const deviceId = etat.etat === "connecte" ? etat.appareil : (precedents?.deviceId ?? "");
  const displayName = precedents?.displayName && precedents.displayName !== userId
    ? precedents.displayName
    : ((await matrixService.fetchDisplayName(userId)) ?? userId);
  const avatarUrl = (await matrixService.getAvatarUrl(userId)) ?? precedents?.avatarUrl;
  return {
    ...precedents,
    homeserverUrl: homeserver || precedents?.homeserverUrl || `https://${userId.split(":")[1] ?? ""}`,
    userId,
    accessToken: "",
    deviceId,
    displayName,
    avatarUrl: avatarUrl || undefined,
  };
}

export const useAuthStore = create<AuthState>((set, get) => {
  /**
   * Enters through `travail`, then opens the session. Whether an approval is
   * awaited is read before the application shows.
   */
  const entrerRust = async (homeserver: string, motDePasse: string | null, creer: boolean, travail: () => Promise<void>) => {
    set({ isLoading: true, error: null });
    await deconnexionEnCours;
    try {
      cachedLoginPassword = motDePasse;
      const precedents = creer ? null : getLiveKitFromExisting(get().credentials);
      await travail();
      const credentials = await identifiantsRust(homeserver, precedents);
      if (!credentials) throw new Error("connexion sans utilisateur");
      const isSuspended = await matrixService.checkSuspended().catch(() => false);
      saveCredentials(credentials);
      if (creer) useBienvenueStore.getState().commencer(credentials.userId);
      set({ credentials, isLoading: false, isSuspended, compteCree: creer });
    } catch (err) {
      // Given up by the person: nothing to tell them.
      const annulee = codeErreur(err) === "M_SION_ANNULEE";
      set({ error: annulee ? null : mapMatrixError(err, homeserver, creer), isLoading: false });
      throw err;
    }
  };
  return {
  credentials: null,
  isLoading: false,
  error: null,
  recoveryKey: null,
  isSuspended: false,
  compteCree: false,
  keyringUnavailable: false,

  login: async (homeserver, username, password) => {
    const core = await import("../services/matrixCore");
    return entrerRust(homeserver, password, false, () => core.connecter(homeserver, username, password));
  },

  loginJeton: async (homeserver, jeton) => {
    set({ isLoading: true, error: null });
    await deconnexionEnCours;
    try {
      const core = await import("../services/matrixCore");
      await core.connecterJeton(homeserver, jeton);
      const credentials = await identifiantsRust(homeserver, getLiveKitFromExisting(get().credentials));
      if (!credentials) throw new Error("connexion sans utilisateur");
      verificationApresConnexion = true;
      saveCredentials(credentials);
      set({ credentials, isLoading: false });
    } catch (err) {
      // Refused token: expired (~2 min) or already used.
      const refuse = typeof err === "string" && /\bM_(FORBIDDEN|INVALID_TOKEN|UNAUTHORIZED)\b/.test(err);
      set({ error: refuse ? i18n.t("qr.loginTokenInvalid") : mapMatrixError(err), isLoading: false });
      throw err;
    }
  },

  register: async (homeserver, demande) => {
    // The core signs up then signs in as a new device.
    const core = await import("../services/matrixCore");
    return entrerRust(homeserver, demande.motDePasse, true, () => core.inscrire(homeserver, demande));
  },

  entrerParNavigateur: async (homeserver, fournisseur, creer) => {
    const core = await import("../services/matrixCore");
    return entrerRust(homeserver, null, creer, () => core.entrerParNavigateur(homeserver, fournisseur, creer));
  },

  checkSuspendedStatus: async () => {
    const suspended = await matrixService.checkSuspended();
    set({ isSuspended: suspended });
  },

  restoreSession: async () => {
    // The session of the core is the one that counts (file + keyring of the
    // system).
    set({ isLoading: true, error: null, keyringUnavailable: false });
    try {
      const { reprendre } = await import("../services/matrixCore");
      if (!(await reprendre())) {
        clearCredentials();
        set({ isLoading: false, credentials: null });
        return;
      }
      const precedents = loadCredentials();
      const { info } = await import("@tauri-apps/plugin-log");
      void info(`[Sion][auth] reprise (moteur Rust) : identifiants locaux de ${precedents?.userId ?? "personne"}`).catch(() => {});
      const credentials = await identifiantsRust(undefined, precedents);
      if (!credentials) {
        set({ isLoading: false, credentials: null });
        return;
      }
      saveCredentials(credentials);
      set({ credentials, isLoading: false });
      if (await matrixService.checkSuspended().catch(() => false)) set({ isSuspended: true });
    } catch (err) {
      set({ error: mapMatrixError(err), isLoading: false, credentials: null, keyringUnavailable: estTrousseauIndisponible(err) });
    }
    return;
  },

  logout: () => {
    // Save last homeserver and username for pre-filling the login form
    const creds = get().credentials;
    if (creds) {
      localStorage.setItem("sion_last_homeserver", creds.homeserverUrl);
      localStorage.setItem("sion_last_username", creds.userId);
    }
    // In order, BEFORE closing the session: leave the call (the signed-out
    // phone would stay in it, heard and shown), then remove the push, which
    // needs the session. Started in parallel, the session would go first and
    // the push would stay declared.
    deconnexionEnCours = (async () => {
      const [{ useAppStore }, voix, android, push, reprise] = await Promise.all([
        import("./useAppStore"),
        import("../hooks/useVoiceChannel"),
        import("../services/androidVoiceService"),
        import("../services/pushService"),
        import("../services/reconnexionVocale"),
      ]);
      // A resumption in progress would join the call again with the next
      // session.
      reprise.arreterReconnexion();
      if (useAppStore.getState().connectedVoiceChannel) await voix.cleanupVoiceOnKick().catch(() => {});
      android.stopVoiceService();
      await push.unregisterPusher().catch(() => {});
      useAppStore.setState({ lastReadMessageId: {} });
      localStorage.removeItem("sion-last-read");
    })()
      .catch(() => {})
      .then(() => matrixService.logout());
    // No decrypted media left on the disk after signing out.
    void import("@tauri-apps/api/core")
      .then(({ invoke }) => invoke("vider_medias_temporaires"))
      .catch(() => {});
    clearCredentials();
    oublierReglagesDuCompte();
    useRecentEmojisStore.getState().clear();
    useBienvenueStore.getState().finir();
    useAdminStore.getState().reset();
    set({ credentials: null, error: null, recoveryKey: null, isSuspended: false, compteCree: false });
  },

  updateCredentials: (partial) => {
    const credentials = get().credentials;
    if (!credentials) return;
    const updated = { ...credentials, ...partial };
    saveCredentials(updated);
    set({ credentials: updated });
  },

  setRecoveryKey: (key) => set({ recoveryKey: key }),

  clearError: () => set({ error: null }),
  };
});

/** `CoffreIndisponible` error of the core (see `sion-matrix/src/lib.rs`). */
function estTrousseauIndisponible(err: unknown): boolean {
  return /trousseau du système indisponible/.test(String(err));
}

/** Refusal in one sentence; otherwise, the received message. */
function mapMatrixError(err: unknown, homeserver = "", creer = false): string {
  const t = i18n.t.bind(i18n);
  if (estTrousseauIndisponible(err)) return t("auth.errorKeyringUnavailable");
  const phrase = phraseErreur(err, nomServeur(homeserver), creer);
  if (phrase) return phrase;
  // Moteur Rust : l'erreur arrive en texte (« …[403 / M_FORBIDDEN] … »).
  const texte = err instanceof Error ? err.message : typeof err === "string" ? err : undefined;
  if (texte && /fetch|network|ECONNREFUSED|error sending request|connection refused|dns error|timed out/i.test(texte)) {
    return t("auth.errorServerUnreachable");
  }
  return texte ?? t("auth.errorGeneric");
}

function getLiveKitFromExisting(credentials: AuthCredentials | null) {
  if (!credentials) return {};
  return {
    livekitUrl: credentials.livekitUrl,
    livekitApiKey: credentials.livekitApiKey,
    livekitApiSecret: credentials.livekitApiSecret,
  };
}

// The transformations of the chat must neither keep the text of a closed
// session, nor share it with another account or another server.
const arreterCacheRendus = useAuthStore.subscribe((etat, avant) => {
  if (etat.credentials?.userId !== avant.credentials?.userId
    || etat.credentials?.homeserverUrl !== avant.credentials?.homeserverUrl) viderCachesRendusMessages();
});
if (import.meta.hot) import.meta.hot.dispose(arreterCacheRendus);
