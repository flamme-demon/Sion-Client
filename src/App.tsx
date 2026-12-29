import { useEspaces } from "./hooks/useEspaces";
import { GestionEspaces } from "./components/sidebar/GestionEspaces";
import { Suspense, lazy, useEffect, useEffectEvent, useState, useCallback, useRef } from "react";
import { Sidebar } from "./components/layout/Sidebar";
import { MainArea } from "./components/layout/MainArea";
import { NavigationMobile } from "./components/mobile/NavigationMobile";
import { useRetourMobile } from "./hooks/useRetourMobile";
import { terminerDemarrage } from "./services/demarrage";

function InterfacePrete() {
  useEffect(terminerDemarrage, []);
  return null;
}

// Heavy screens kept out of the startup chunk (memory): the chat does not need
// them to paint; each one joins its own chunk when first shown (the existing
// Suspense boundaries already cover these renders).
const AdminPanel = lazy(() =>
  import("./components/layout/AdminPanel").then((m) => ({ default: m.AdminPanel })),
);
const SettingsPanel = lazy(() =>
  import("./components/layout/SettingsPanel").then((m) => ({ default: m.SettingsPanel })),
);
const LoginPage = lazy(() =>
  import("./pages/LoginPage").then((m) => ({ default: m.LoginPage })),
);
const RecoveryKeyModal = lazy(() =>
  import("./components/RecoveryKeyModal").then((m) => ({ default: m.RecoveryKeyModal })),
);
const UserContextMenu = lazy(() =>
  import("./components/sidebar/UserContextMenu").then((m) => ({ default: m.UserContextMenu })),
);

/**
 * Warming up of the lazy screens: without it, the first click on "Settings" (or
 * Admin, or the share options) paid for the loading AND the transformation of
 * the chunk. See `services/lazyScreens` (also triggered when the button is
 * hovered).
 */

/**
 * Opening indicator of a lazy screen: discreet, centred, without making the
 * rest flicker (the local fallback only replaces the overlay).
 */
function LazyScreenFallback() {
  return (
    <div style={{
      position: 'fixed', inset: 0, zIndex: 400,
      display: 'flex', alignItems: 'center', justifyContent: 'center',
      background: 'color-mix(in srgb, var(--color-surface) 55%, transparent)',
    }}>
      <div style={{
        width: 28, height: 28, borderRadius: '50%',
        border: '3px solid var(--color-outline-variant)',
        borderTopColor: 'var(--color-primary)',
        animation: 'sion-lazy-spin 0.9s linear infinite',
      }} />
      <style>{'@keyframes sion-lazy-spin { to { transform: rotate(360deg); } }'}</style>
    </div>
  );
}
import { MobileVoiceBar } from "./components/mobile/MobileVoiceBar";
import { MemePopWeb } from "./components/mobile/MemePopWeb";
import { ChoixSalonPartage } from "./components/mobile/ChoixSalonPartage";
import { installerPartagesRecus } from "./services/partageRecu";
import { ConnectionStatusBanner } from "./components/ConnectionStatusBanner";
import { UpdateBanner } from "./components/layout/UpdateBanner";
import { DownloadToast } from "./components/layout/DownloadToast";
import { useAppStore } from "./stores/useAppStore";
import { useAuthStore } from "./stores/useAuthStore";
import { useMatrixStore } from "./stores/useMatrixStore";
import { useAdminStore } from "./stores/useAdminStore";
import { usePendingUsersStore } from "./stores/usePendingUsersStore";
import { useKeyboardShortcuts } from "./hooks/useKeyboardShortcuts";
import { useMutedSpeakDetection } from "./hooks/useMutedSpeakDetection";
import { useVoiceChannel } from "./hooks/useVoiceChannel";
import { shouldAutoJoinVoice } from "./services/voiceNativeService";
import { preloadHeavyScreens } from "./services/lazyScreens";
import { useSettingsStore } from "./stores/useSettingsStore";
import { useLayoutStore } from "./stores/useLayoutStore";
import { useIsMobile } from "./hooks/useIsMobile";
import { AttenteValidation } from "./components/entree/AttenteValidation";
import { Bienvenue } from "./components/entree/Bienvenue";
import { useBienvenueStore } from "./stores/useBienvenueStore";
import { useAvisValidation } from "./hooks/useAvisValidation";
import { updateVoiceService } from "./services/androidVoiceService";
import { useTranslation } from "react-i18next";
import { enregistrerRejoindre } from "./services/reconnexionVocale";
import { CarteReconnexion } from "./components/sidebar/CarteReconnexion";
import { installerLiensEntrants, ouvrirEspaceInvitation, useInvitationStore } from "./services/invitationEntrante";

export default function App() {
  useEspaces();
  const { t } = useTranslation();
  const showAdmin = useAppStore((s) => s.showAdmin);
  const showSettings = useAppStore((s) => s.showSettings);
  // Side of the main menu (left or right), see "Layouts".
  const userContextMenu = useAppStore((s) => s.userContextMenu);
  const closeUserContextMenu = useAppStore((s) => s.closeUserContextMenu);
  const connectedVoice = useAppStore((s) => s.connectedVoiceChannel);
  const credentials = useAuthStore((s) => s.credentials);
  const isSuspended = useAuthStore((s) => s.isSuspended);
  const restoreSession = useAuthStore((s) => s.restoreSession);
  // Invitations to create an account opened by Android (MainActivity).
  useEffect(() => installerLiensEntrants(() => useAuthStore.getState().credentials !== null), []);
  // Files and links sent to Sion through "Share" (MainActivity).
  useEffect(() => installerPartagesRecus(), []);
  const invitationDejaConnecte = useInvitationStore((s) => s.dejaConnecte);
  const initRust = useMatrixStore((s) => s.initRust);
  // Warms up the lazy screens shortly after the sign-in. Only once signed in:
  // nothing to preload on the login screen.
  useEffect(() => {
    if (!credentials) return;
    preloadHeavyScreens(300);
  }, [credentials]);

  const connectionStatus = useMatrixStore((s) => s.connectionStatus);
  // Account created with an invitation to a space: opened once approved.
  const utilisateurConnecte = credentials?.userId;
  useEffect(() => {
    if (utilisateurConnecte && !isSuspended && connectionStatus === "connected") void ouvrirEspaceInvitation(utilisateurConnecte);
  }, [utilisateurConnecte, isSuspended, connectionStatus]);
  // Account waiting for approval: checked again every 30 s and when coming back
  // to the application. The approval opens the application without an action.
  useEffect(() => {
    if (!isSuspended) return;
    const verifier = () => {
      if (document.visibilityState === "visible") useAuthStore.getState().checkSuspendedStatus().catch(() => {});
    };
    const minuterie = window.setInterval(verifier, 30_000);
    document.addEventListener("visibilitychange", verifier);
    return () => {
      window.clearInterval(minuterie);
      document.removeEventListener("visibilitychange", verifier);
    };
  }, [isSuspended]);
  // A waiting account is in no room: the first one that arrives follows the
  // approval. Read again at that moment, the screen opens without waiting for
  // 30 s.
  const nombreSalons = useMatrixStore((s) => s.channels.length);
  useEffect(() => {
    if (isSuspended && nombreSalons > 0) useAuthStore.getState().checkSuspendedStatus().catch(() => {});
  }, [isSuspended, nombreSalons]);
  useAvisValidation(!!credentials, isSuspended);
  const bienvenue = useBienvenueStore((s) => s.utilisateur);
  const fetchAdminData = useAdminStore((s) => s.fetchAdminData);
  const adminInitialized = useAdminStore((s) => s.initialized);
  const isAdmin = useAdminStore((s) => s.isAdmin);
  const startAdminCheck = useAdminStore((s) => s.startAdminCheck);
  const stopAdminCheck = useAdminStore((s) => s.stopAdminCheck);
  const startPendingListener = usePendingUsersStore((s) => s.startListening);
  const stopPendingListener = usePendingUsersStore((s) => s.stopListening);
  const [sessionChecked, setSessionChecked] = useState(false);
  const [mutedSpeakWarning, setMutedSpeakWarning] = useState(false);
  const isMobile = useIsMobile();

  const { joinVoiceChannel, leaveVoiceChannel } = useVoiceChannel();
  const backToast = useRetourMobile(isMobile, leaveVoiceChannel);
  const joinVoice = useEffectEvent(joinVoiceChannel);
  // Reconnection after a lost session: same path as a click.
  useEffect(() => {
    enregistrerRejoindre((salon) => joinVoice(salon));
  }, []);
  const leaveVoice = useEffectEvent(leaveVoiceChannel);
  /** Microphone / deafen state before a phone call (Android). */
  const avantAppelRef = useRef<{ muted: boolean; deafened: boolean } | null>(null);

  // Listen for Android foreground service notification actions
  useEffect(() => {
    (window as unknown as Record<string, unknown>).__SION_VOICE_ACTION__ = (action: string) => {
      if (action === "mute") useAppStore.getState().toggleMute();
      if (action === "deafen") useAppStore.getState().toggleDeafen();
      if (action === "disconnect") {
        const voiceId = useAppStore.getState().connectedVoiceChannel;
        if (voiceId) leaveVoice(voiceId);
      }
      // Phone call answered: deafened (microphone off, nothing from the room)
      // during the call; hung up: previous state restored.
      if (action === "appel-debut") {
        const s = useAppStore.getState();
        avantAppelRef.current = { muted: s.isMuted, deafened: s.isDeafened };
        if (!s.isDeafened) s.toggleDeafen();
      }
      if (action === "appel-fin" && avantAppelRef.current) {
        const avant = avantAppelRef.current;
        avantAppelRef.current = null;
        const s = useAppStore.getState();
        if (!avant.deafened && s.isDeafened) s.toggleDeafen();
        // Deafening had turned the microphone off: give it back its previous
        // state.
        setTimeout(() => {
          const apres = useAppStore.getState();
          if (apres.isMuted !== avant.muted) apres.toggleMute(true);
        }, 300);
      }
    };
    // Android notifications (MainActivity): touching one opens the room,
    // "Reply" replies. When the notification started the app, the session and
    // the rooms arrive after the page: wait for the room, 90 s at most (20 s
    // was too short for a cold start on a slow network).
    const quandSalonConnu = (roomId: string, suite: (salon: { id: string; hasVoice: boolean }) => void) => {
      let essais = 0;
      const essayer = () => {
        const salon = useMatrixStore.getState().channels.find(c => c.id === roomId);
        if (salon) suite(salon);
        else if (++essais < 90) setTimeout(essayer, 1000);
        else console.warn("[Sion][notification] salon jamais chargé :", roomId);
      };
      essayer();
    };
    (window as unknown as Record<string, unknown>).__SION_OPEN_ROOM__ = (roomId: string, eventId?: string) => {
      quandSalonConnu(roomId, (channel) => {
        useAppStore.getState().setActiveChannel(channel.id, channel.hasVoice);
        useAppStore.getState().setMobileView("chat");
        useMatrixStore.getState().loadRoomHistory(roomId);
        // Down to the message itself.
        if (eventId) setTimeout(() => void import("./services/allerAuMessage").then((m) => m.allerAuMessage(eventId)), 300);
      });
    };
    (window as unknown as Record<string, unknown>).__SION_REPONDRE__ = (roomId: string, eventId: string, texte: string) => {
      if (!texte.trim()) return;
      quandSalonConnu(roomId, () => {
        void import("./services/matrixService").then((ms) =>
          (eventId ? ms.sendReply(roomId, eventId, texte) : ms.sendTextMessage(roomId, texte)).catch(console.error),
        );
      });
    };

    return () => {
      delete (window as unknown as Record<string, unknown>).__SION_VOICE_ACTION__;
      delete (window as unknown as Record<string, unknown>).__SION_OPEN_ROOM__;
      delete (window as unknown as Record<string, unknown>).__SION_REPONDRE__;
    };
  }, []);

  // Note: notification actions are handled via broadcast → __SION_VOICE_ACTION__
  // No need for pendingActions consumption — the broadcast reaches JS directly

  // Sync mute/deafen state to Android foreground service notification
  const isMuted = useAppStore((s) => s.isMuted);
  const isDeafened = useAppStore((s) => s.isDeafened);
  const channels = useMatrixStore((s) => s.channels);
  const lastNotifState = useRef({ muted: false, deafened: false });
  useEffect(() => {
    if (!connectedVoice) return;
    // Only update notification if mute/deafen actually changed
    if (lastNotifState.current.muted === isMuted && lastNotifState.current.deafened === isDeafened) return;
    lastNotifState.current = { muted: isMuted, deafened: isDeafened };
    const channelName = channels.find(c => c.id === connectedVoice)?.name || "Voice";
    updateVoiceService(channelName, isMuted, isDeafened);
  }, [connectedVoice, isMuted, isDeafened, channels]);

  useKeyboardShortcuts();
  useMutedSpeakDetection(useCallback(() => {
    setMutedSpeakWarning(true);
    setTimeout(() => setMutedSpeakWarning(false), 3000);
  }, []));

  // Auto-join voice channel via zustand subscribe (outside React render cycle)
  useEffect(() => {
    const unsub = useAppStore.subscribe((state, prev) => {
      if (state.pendingAutoJoinVoice && state.pendingAutoJoinVoice !== prev.pendingAutoJoinVoice) {
        const roomId = state.pendingAutoJoinVoice;
        useAppStore.getState().setPendingAutoJoinVoice(null);
        // Short delay for reconnect, longer for initial mobile auto-join
        const isReconnect = useMatrixStore.getState().connectionStatus === "connected";
        setTimeout(() => {
          // Never collide with a manual join in progress nor steal an active
          // session (a race between auto-join and a click jammed the native
          // session).
          const { connectedVoiceChannel, connectingVoiceChannel } = useAppStore.getState();
          if (!shouldAutoJoinVoice(roomId, connectedVoiceChannel, connectingVoiceChannel)) return;
          joinVoice(roomId).catch((err: unknown) =>
            console.error("[Sion] Auto-join voice failed:", err)
          );
        }, isReconnect ? 500 : 3000);
      }
    });
    return unsub;
  }, []);

  // Restore session on mount
  useEffect(() => {
    restoreSession().finally(() => setSessionChecked(true));
  }, [restoreSession]);

  // Init Matrix sync when credentials are available
  useEffect(() => {
    if (credentials && connectionStatus === "disconnected") {
      initRust();
    }
  }, [credentials, connectionStatus, initRust]);

  // Restore the soundboard panel open/closed state from the previous
  // session. Fires once on mount; subsequent toggles are already synced to
  // the persisted setting by the dock store (`sion-layout`).
  useEffect(() => {
    const layout = useLayoutStore.getState();
    const soundboardOpen = layout.panneaux.includes("soundboard");
    if (useSettingsStore.getState().soundboardOpenAtLaunch && !soundboardOpen) {
      layout.ouvrirPanneau("soundboard");
    }
  }, []);

  // Register push notifications when connected + sync room names for Android
  useEffect(() => {
    if (connectionStatus !== "connected" || !credentials) return;

    let annule = false;
    let arreterNotifications: (() => void) | undefined;
    void import("./services/notificationsAndroid").then(({ synchroniserNotificationsAndroid }) => {
      if (!annule) arreterNotifications = synchroniserNotificationsAndroid();
    }).catch(console.error);

    import("./services/pushService").then(({ registerPusher }) => {
      if (annule) return;
      registerPusher();
      // Note: SSE push subscription is NOT used on desktop — the Matrix sync
      // handler in useMatrixStore.ts already manages notifications with proper
      // filtering (mentions, DMs, etc.) and access to decrypted content.
      // SSE push is only used by the Android NtfyListenerService when the app is closed.
    }).catch(() => {});
    return () => {
      annule = true;
      arreterNotifications?.();
    };
  }, [connectionStatus, credentials]);

  // Fetch admin data early to know if user is admin
  useEffect(() => {
    // No token on the interface side: the administration API goes through the
    // core.
    if (credentials?.homeserverUrl && !adminInitialized) {
      fetchAdminData(credentials.homeserverUrl, credentials.accessToken);
    }
  }, [credentials, adminInitialized, fetchAdminData]);

  // Poll admin status changes (promotion/demotion by another admin)
  useEffect(() => {
    if (adminInitialized && connectionStatus === "connected") {
      startAdminCheck();
      return () => stopAdminCheck();
    }
  }, [adminInitialized, connectionStatus, startAdminCheck, stopAdminCheck]);

  // Start pending users listener when admin is confirmed
  useEffect(() => {
    if (isAdmin && connectionStatus === "connected") {
      startPendingListener();
      return () => stopPendingListener();
    }
  }, [isAdmin, connectionStatus, startPendingListener, stopPendingListener]);

  // Spinner only while the session resumes. A sign-in or sign-up in progress
  // keeps the login screen (its button waits): unmounting it erased mode,
  // server, name and token at the first refusal.
  if (!sessionChecked) {
    return (
      <div className="app-loading">
        <div className="app-spinner" />
        <style>{`@keyframes spin { to { transform: rotate(360deg); } }`}</style>
      </div>
    );
  }

  // Not authenticated — show login
  if (!credentials) {
    return (
      <Suspense fallback={null}>
        <LoginPage />
      </Suspense>
    );
  }

  // Account created, waiting for the approval of an admin.
  if (isSuspended) return <><InterfacePrete /><AttenteValidation /></>;

  // New account: key, profile, first space, before the application.
  if (bienvenue === credentials.userId) return <><InterfacePrete /><Bienvenue /></>;

  // Authenticated — show main app
  return (
    <Suspense fallback={
      <div className="app-loading">{t("common.loading")}</div>
    }>
      <div className={`app-root${isMobile ? "" : " app-root--desktop"}`}>
        <InterfacePrete />
        {invitationDejaConnecte && (
          <div
            role="status"
            style={{
              position: "fixed", left: 12, right: 12, top: "calc(env(safe-area-inset-top, 0px) + 12px)", zIndex: 1000,
              display: "flex", alignItems: "center", gap: 12, padding: "12px 16px", borderRadius: 16,
              background: "var(--color-secondary-container)", color: "var(--color-on-secondary-container)",
              fontSize: 13, lineHeight: 1.45, boxShadow: "0 4px 16px rgba(0,0,0,0.25)",
            }}
          >
            <span style={{ flex: 1 }}>{t("auth.invitationSignedIn", { server: invitationDejaConnecte })}</span>
            <button
              type="button"
              onClick={() => useInvitationStore.getState().oublier()}
              style={{ border: "none", background: "transparent", color: "inherit", fontWeight: 600, fontFamily: "inherit", cursor: "pointer", padding: 8 }}
            >
              {t("common.close")}
            </button>
          </div>
        )}
        <GestionEspaces />
        {isMobile ? <NavigationMobile /> : <>
          <Sidebar />
          <MainArea />
        </>}

        {/* Panels: overlay on mobile, side panel on desktop */}
        {/* Each lazy overlay has ITS own Suspense (null fallback): without it,
            loading the chunk would make the whole screen flicker. */}
        {showAdmin && <Suspense fallback={<LazyScreenFallback />}><AdminPanel /></Suspense>}
        {showSettings && <Suspense fallback={<LazyScreenFallback />}><SettingsPanel /></Suspense>}
        <Suspense fallback={null}><RecoveryKeyModal /></Suspense>
        <ConnectionStatusBanner />
        <UpdateBanner />
        <DownloadToast />
        {userContextMenu && (
          <Suspense fallback={null}>
            <UserContextMenu
              key={userContextMenu.userId}
              {...userContextMenu}
              onClose={closeUserContextMenu}
            />
          </Suspense>
        )}

        {/* Mobile voice bar with PTT */}
        {isMobile && connectedVoice && <MobileVoiceBar />}
        {isMobile && !connectedVoice && <CarteReconnexion mobile />}
        <MemePopWeb />
        <ChoixSalonPartage />

        {mutedSpeakWarning && (
          <div style={{
            position: 'fixed',
            bottom: isMobile && connectedVoice ? 140 : 80,
            left: '50%',
            transform: 'translateX(-50%)',
            background: 'var(--color-error-container)',
            color: 'var(--color-on-error-container)',
            padding: '10px 20px',
            borderRadius: 12,
            fontSize: 13,
            fontWeight: 500,
            zIndex: 1000,
            animation: 'fadeIn 200ms',
            pointerEvents: 'none',
          }}>
            {t("settings.mutedSpeakWarning")}
          </div>
        )}

        {backToast && (
          <div style={{
            position: 'fixed',
            bottom: 40,
            left: '50%',
            transform: 'translateX(-50%)',
            background: 'var(--color-surface-container-highest)',
            color: 'var(--color-on-surface)',
            padding: '10px 20px',
            borderRadius: 12,
            fontSize: 13,
            fontWeight: 500,
            zIndex: 1000,
            animation: 'fadeIn 200ms',
            pointerEvents: 'none',
            whiteSpace: 'nowrap',
          }}>
            {t("app.pressBackAgain")}
          </div>
        )}
      </div>
    </Suspense>
  );
}
