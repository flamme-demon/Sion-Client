import { create } from "zustand";
import i18n from "../i18n";
import type { AuthCredentials } from "../types/auth";
import * as matrixService from "../services/matrixService";
import { useAdminStore } from "./useAdminStore";
import { useBienvenueStore } from "./useBienvenueStore";
import { useRecentEmojisStore } from "./useRecentEmojisStore";
import { oublierReglagesDuCompte } from "./useSettingsStore";
import { mirrorSessionToAppData } from "../services/sessionPersist";
import { moteurRust } from "../services/moteur";
import { viderCachesRendusMessages } from "../utils/cacheRendusMessages";
import { codeErreur, nomServeur, phraseErreur, type DemandeCompte } from "../services/entree";

const STORAGE_KEY = "sion_auth_credentials";
/** Moteur Rust : clé distincte, sans jeton (il reste dans le cœur), jamais
 *  recopiée hors de la webview (`sessionPersist` ne connaît que la clé JS).
 *  En développement, les deux moteurs partagent le même `localStorage`. */
const STORAGE_KEY_RUST = "sion_auth_credentials_rust";
const cleStockage = () => (moteurRust() ? STORAGE_KEY_RUST : STORAGE_KEY);

// Module-level password cache for UIA callback during cross-signing bootstrap
// NEVER persisted — only kept in memory during the login flow
let cachedLoginPassword: string | null = null;
export function getCachedLoginPassword(): string | null { return cachedLoginPassword; }
export function clearCachedLoginPassword(): void { cachedLoginPassword = null; }

// Déconnexion en cours (appel quitté, push retiré, puis session fermée) : une
// nouvelle connexion l'attend, sinon cette fermeture tomberait sur elle.
let deconnexionEnCours: Promise<void> = Promise.resolve();

// Connexion par le QR code d'un autre appareil : la vérification est lancée
// d'elle-même dès que le cœur sait l'appareil non vérifié.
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
  /** Compte en attente de la validation d'un admin. */
  isSuspended: boolean;
  /** Ce compte vient d'être créé ici : l'écran d'attente le dit. */
  compteCree: boolean;
  /** Moteur Rust : le trousseau du système n'a pas rendu la session (verrouillé,
   *  pas encore prêt). Elle est intacte : on propose de réessayer plutôt que
   *  de se reconnecter, ce qui créerait un nouvel appareil. */
  keyringUnavailable: boolean;

  login: (homeserver: string, username: string, password: string) => Promise<void>;
  /** Moteur Rust : connexion par le jeton lu dans le QR code d'un autre
   *  appareil du compte (connexionQr.ts). */
  loginJeton: (homeserver: string, jeton: string) => Promise<void>;
  register: (homeserver: string, demande: DemandeCompte) => Promise<void>;
  /** Moteur Rust : entre par la page du serveur, ou d'un fournisseur. */
  entrerParNavigateur: (homeserver: string, fournisseur: { id?: string } | null, creer: boolean) => Promise<void>;
  checkSuspendedStatus: () => Promise<void>;
  restoreSession: () => Promise<void>;
  logout: () => void;
  setLiveKitConfig: (url: string, apiKey: string, apiSecret: string) => void;
  updateCredentials: (partial: Partial<AuthCredentials>) => void;
  setRecoveryKey: (key: string) => void;
  clearError: () => void;
}

function saveCredentials(credentials: AuthCredentials) {
  localStorage.setItem(cleStockage(), JSON.stringify(credentials));
  // Mirror outside the webview profile so a localStorage purge
  // doesn't force a re-login. Fire-and-forget; no-op on web.
  if (!moteurRust()) void mirrorSessionToAppData();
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
  // Reflect the cleared state in the app-data mirror too (logout must not
  // leave a stale session that re-hydrates on next boot).
  if (!moteurRust()) void mirrorSessionToAppData();
}

/** Moteur Rust : identifiants de l'interface une fois le cœur connecté (après
 *  connexion, inscription ou reprise). Le jeton reste dans le cœur. */
async function identifiantsRust(homeserver: string | undefined, precedents: Partial<AuthCredentials> | null): Promise<AuthCredentials | null> {
  const { etatConnexion } = await import("../services/matrixCore");
  const etat = await etatConnexion();
  // Hors ligne à la reprise : la session est gardée, on repart des derniers
  // identifiants connus.
  const userId = etat.etat === "connecte" ? etat.utilisateur : precedents?.userId;
  if (!userId) return null;
  // Des identifiants d'un AUTRE compte ne servent à rien ici — et leur nom
  // d'affichage finirait poussé sur celui-ci (vu le 27/09 : le compte de test
  // renommé du nom de la session JS, en développement où les deux moteurs
  // partagent le même stockage).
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
  /** Moteur Rust : entre par `travail`, puis ouvre la session. L'attente
   *  d'une validation est lue avant d'afficher l'application. */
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
      // Abandonnée par la personne : rien à lui apprendre.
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
    if (moteurRust()) {
      const core = await import("../services/matrixCore");
      return entrerRust(homeserver, password, false, () => core.connecter(homeserver, username, password));
    }
    set({ isLoading: true, error: null });
    await deconnexionEnCours;
    try {
      // Cache password for UIA callback during cross-signing bootstrap
      cachedLoginPassword = password;
      const client = await matrixService.initMatrixClient({
        homeserverUrl: homeserver,
        userId: username,
        password,
      });

      const userId = client.getUserId() || username;
      const deviceId = client.getDeviceId() || "";

      // Fetch real display name from profile
      let displayName = userId;
      const profileName = await matrixService.fetchDisplayName(userId);
      if (profileName) displayName = profileName;

      // Fetch avatar URL
      const avatarUrl = await matrixService.getAvatarUrl(userId);

      const credentials: AuthCredentials = {
        homeserverUrl: homeserver,
        userId,
        accessToken: client.getAccessToken() || "",
        deviceId,
        displayName,
        avatarUrl: avatarUrl || undefined,
        ...getLiveKitFromExisting(get().credentials),
      };

      saveCredentials(credentials);
      set({ credentials, isLoading: false });
    } catch (err) {
      set({ error: mapMatrixError(err), isLoading: false });
      throw err;
    }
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
      // Jeton refusé : expiré (~2 min) ou déjà servi.
      const refuse = typeof err === "string" && /\bM_(FORBIDDEN|INVALID_TOKEN|UNAUTHORIZED)\b/.test(err);
      set({ error: refuse ? i18n.t("qr.loginTokenInvalid") : mapMatrixError(err), isLoading: false });
      throw err;
    }
  },

  register: async (homeserver, demande) => {
    if (moteurRust()) {
      // Le cœur s'inscrit puis se connecte comme nouvel appareil.
      const core = await import("../services/matrixCore");
      return entrerRust(homeserver, demande.motDePasse, true, () => core.inscrire(homeserver, demande));
    }
    set({ isLoading: true, error: null });
    await deconnexionEnCours;
    try {
      await matrixService.registerUser(homeserver, demande.identifiant, demande.motDePasse, undefined, demande.jeton);
      // Auto-login after registration
      await get().login(homeserver, demande.identifiant, demande.motDePasse);
      set({ isSuspended: await matrixService.checkSuspended(), compteCree: true });
    } catch (err) {
      set({ error: mapMatrixError(err, homeserver, true), isLoading: false });
      throw err;
    }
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
    if (moteurRust()) {
      // La session fait foi dans le cœur (fichier + coffre du système).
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
    }
    const saved = loadCredentials();
    if (!saved || !saved.accessToken) return;

    set({ isLoading: true, error: null });
    try {
      const client = await matrixService.initMatrixClient({
        homeserverUrl: saved.homeserverUrl,
        userId: saved.userId,
        accessToken: saved.accessToken,
        deviceId: saved.deviceId,
      });
      // Update deviceId in credentials if it was missing
      const deviceId = client.getDeviceId();
      if (deviceId && deviceId !== saved.deviceId) {
        saved.deviceId = deviceId;
        saveCredentials(saved);
      }
      // Don't fetch displayName from server here — we keep the local value.
      // It will be pushed to the server AFTER the initial sync completes
      // (see useMatrixStore sync handler) to avoid being overwritten by
      // stale m.room.member events during sync.
      if (!saved.displayName || saved.displayName === saved.userId) {
        const profileName = await matrixService.fetchDisplayName(saved.userId);
        if (profileName) saved.displayName = profileName;
      }
      // Always refresh avatarUrl from server
      const avatarUrl = await matrixService.getAvatarUrl(saved.userId);
      if (avatarUrl) {
        saved.avatarUrl = avatarUrl;
      }
      if (saved.displayName || saved.avatarUrl) {
        saveCredentials(saved);
      }
      set({ credentials: saved, isLoading: false });
      // Check if account is suspended
      const suspended = await matrixService.checkSuspended();
      if (suspended) set({ isSuspended: true });
    } catch (err) {
      clearCredentials();
      set({ error: mapMatrixError(err), isLoading: false, credentials: null });
    }
  },

  logout: () => {
    // Save last homeserver and username for pre-filling the login form
    const creds = get().credentials;
    if (creds) {
      localStorage.setItem("sion_last_homeserver", creds.homeserverUrl);
      localStorage.setItem("sion_last_username", creds.userId);
    }
    // Dans l'ordre, AVANT de fermer la session : quitter l'appel (le
    // téléphone déconnecté restait dans l'appel, entendu et affiché — 30/09),
    // puis retirer le push, qui a besoin de la session. Lancés en parallèle,
    // la session partait d'abord et le push restait déclaré.
    deconnexionEnCours = (async () => {
      const [{ useAppStore }, voix, android, push, reprise] = await Promise.all([
        import("./useAppStore"),
        import("../hooks/useVoiceChannel"),
        import("../services/androidVoiceService"),
        import("../services/pushService"),
        import("../services/reconnexionVocale"),
      ]);
      // Une reprise en cours rejoindrait l'appel avec la session suivante.
      reprise.arreterReconnexion();
      if (useAppStore.getState().connectedVoiceChannel) await voix.cleanupVoiceOnKick().catch(() => {});
      android.stopVoiceService();
      await push.unregisterPusher().catch(() => {});
      useAppStore.setState({ lastReadMessageId: {} });
      localStorage.removeItem("sion-last-read");
    })()
      .catch(() => {})
      .then(() => matrixService.logout());
    // Plus aucun média déchiffré sur le disque après la déconnexion.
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

  setLiveKitConfig: (url, apiKey, apiSecret) => {
    const credentials = get().credentials;
    if (!credentials) return;
    const updated = { ...credentials, livekitUrl: url, livekitApiKey: apiKey, livekitApiSecret: apiSecret };
    saveCredentials(updated);
    set({ credentials: updated });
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

/** Erreur `CoffreIndisponible` du cœur (voir `sion-matrix/src/lib.rs`). */
function estTrousseauIndisponible(err: unknown): boolean {
  return /trousseau du système indisponible/.test(String(err));
}

/** Refus en une phrase ; à défaut, le message reçu. */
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

// Les transformations du chat ne doivent pas conserver le texte d'une session
// fermée, ni le partager avec un autre compte ou un autre serveur.
const arreterCacheRendus = useAuthStore.subscribe((etat, avant) => {
  if (etat.credentials?.userId !== avant.credentials?.userId
    || etat.credentials?.homeserverUrl !== avant.credentials?.homeserverUrl) viderCachesRendusMessages();
});
if (import.meta.hot) import.meta.hot.dispose(arreterCacheRendus);
