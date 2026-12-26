/**
 * Screen shares whose video is hidden: the server stops sending it (neither
 * data nor decoding). Useful on mobile data, on battery, or when nobody
 * watches; the sound of the share goes on. The Rust engine keeps the same list
 * (it applies it to new subscriptions) and forgets it when leaving the voice
 * room: here too.
 */
import { create } from "zustand";
import { useAppStore } from "./useAppStore";
import { useLiveKitStore } from "./useLiveKitStore";
import { useSettingsStore } from "./useSettingsStore";

interface VideoMasqueeState {
  masquees: ReadonlySet<string>;
  /** Hides or shows the video of the share of `expediteur`. */
  basculer: (expediteur: string) => void;
  /** Hides without toggling (mobile network): the notice offers to show it. */
  masquer: (expediteur: string) => void;
}

function appliquer(expediteur: string, visible: boolean): void {
  void import("../services/voiceNativeService")
    .then((m) => m.setVoiceNativeShareVideoVisible(expediteur, visible))
    .catch((err) => console.warn("[Sion][partage] vidéo masquée : échec", err));
}

export const useVideoMasqueeStore = create<VideoMasqueeState>((set, get) => ({
  masquees: new Set(),
  basculer: (expediteur) => {
    const masquer = !get().masquees.has(expediteur);
    const suivantes = new Set(get().masquees);
    if (masquer) suivantes.add(expediteur);
    else suivantes.delete(expediteur);
    set({ masquees: suivantes });
    appliquer(expediteur, !masquer);
  },
  masquer: (expediteur) => {
    if (get().masquees.has(expediteur)) return;
    set({ masquees: new Set(get().masquees).add(expediteur) });
    appliquer(expediteur, false);
  },
}));

// Leaving the voice room: the engine forgets the hidden videos, the interface
// too.
useAppStore.subscribe((etat, avant) => {
  if (avant.connectedVoiceChannel && !etat.connectedVoiceChannel && useVideoMasqueeStore.getState().masquees.size > 0) {
    useVideoMasqueeStore.setState({ masquees: new Set() });
  }
});

// --- Phone ---

/** Screen shares being received (LiveKit identities). */
function partagesRecus(): string[] {
  return useLiveKitStore.getState().participants.filter((p) => p.isScreenSharing).map((p) => p.identity);
}

/** Mobile data (4G/5G) rather than Wi-Fi: Chromium tells it on Android. */
function surReseauMobile(): boolean {
  const connexion = (navigator as Navigator & { connection?: { type?: string } }).connection;
  return connexion?.type === "cellular";
}

if (typeof document !== "undefined") {
  // Sion in the background or screen off: receiving the video serves nothing
  // and costs battery and data. Hidden automatically, shown again on return,
  // except those the user had hidden.
  const enArrierePlan = new Set<string>();
  document.addEventListener("visibilitychange", () => {
    const { masquees } = useVideoMasqueeStore.getState();
    if (document.visibilityState !== "visible") {
      for (const id of partagesRecus()) {
        if (masquees.has(id) || enArrierePlan.has(id)) continue;
        enArrierePlan.add(id);
        appliquer(id, false);
      }
    } else {
      for (const id of enArrierePlan) {
        if (!masquees.has(id)) appliquer(id, true);
      }
      enArrierePlan.clear();
    }
  });

  // Mobile data: a new share arrives with its video hidden ("Screen shares on
  // the mobile network" setting), the notice offers to show it.
  let connus = new Set<string>();
  useLiveKitStore.subscribe((etat) => {
    const actuels = new Set(etat.participants.filter((p) => p.isScreenSharing).map((p) => p.identity));
    const nouveaux = [...actuels].filter((id) => !connus.has(id));
    connus = actuels;
    if (nouveaux.length === 0 || useSettingsStore.getState().partagesVideoReseauMobile || !surReseauMobile()) return;
    for (const id of nouveaux) useVideoMasqueeStore.getState().masquer(id);
  });
}
