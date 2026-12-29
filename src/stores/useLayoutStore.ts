import { create } from "zustand";
import { persist } from "zustand/middleware";

// Dimensions of the wide layout. The sidebar unfolds freely between MIN and
// MAX, folds into a rail of icons, or hides.
export const SIDEBAR_DEFAULT_WIDTH = 260;
export const SIDEBAR_MIN_WIDTH = 200;
export const SIDEBAR_MAX_WIDTH = 400;
/** Width of the rail of icons (folded mode). */
export const SIDEBAR_RAIL_WIDTH = 72;

/**
 * Snap thresholds (hysteresis) between the two states. During a drag, a width
 * under MIN means going to the rail. But it takes clearly more to unfold, or a
 * pointer lingering right on the threshold would make the sidebar flicker
 * between the two states.
 */
export const SIDEBAR_RAIL_SNAP_IN = 160;
export const SIDEBAR_RAIL_SNAP_OUT = 190;

/**
 * Unfolded, rail of icons, or hidden (the edge keeps a reveal handle, and
 * Ctrl+B cycles through the three states).
 */
export type SidebarMode = "full" | "rail" | "hidden";

/** Order of the Ctrl+B cycle: unfolded → rail → hidden → unfolded. */
const SIDEBAR_MODE_CYCLE: readonly SidebarMode[] = ["full", "rail", "hidden"];

const PANNEAU_IDS = ["members", "soundboard", "memeboard", "transcript", "pinned"] as const;
export type PanneauId = typeof PANNEAU_IDS[number];
/** The navigation always stays reachable, with a compact geometry. */
export type ModuleId = PanneauId | "espaces";
const ZONES_PANNEAUX = ["left", "right", "top", "bottom"] as const;
export type ZonePanneau = typeof ZONES_PANNEAUX[number];
export const PANNEAUX_BAS_DEFAULT_HEIGHT = 280;
export const PANNEAUX_BAS_MIN_HEIGHT = 100;
export const PANNEAUX_BAS_MAX_HEIGHT = 520;
export const PANNEAU_MIN_WIDTH = 300;
export const PANNEAU_MAX_WIDTH = 520;
export const PANNEAU_DEFAULT_WIDTH = 360;
const estPanneau = (id: unknown): id is PanneauId => PANNEAU_IDS.includes(id as PanneauId);
const borne = (v: unknown, min: number, max: number, defaut: number) =>
  typeof v === "number" && Number.isFinite(v) ? Math.min(max, Math.max(min, v)) : defaut;
const largeurPanneau = (v: unknown) => borne(v, PANNEAU_MIN_WIDTH, PANNEAU_MAX_WIDTH, PANNEAU_DEFAULT_WIDTH);

function persistSoundboardAtLaunch(open: boolean): void {
  import("./useSettingsStore")
    .then(({ useSettingsStore }) => useSettingsStore.getState().setSoundboardOpenAtLaunch(open))
    .catch(() => { /* outside Tauri: no consequence */ });
}

/**
 * Inline screen share area (in the chat): largest height of the video, in % of
 * the window. Reducing it gives room back to the chat.
 */
export const SHARE_VIEW_DEFAULT_VH = 50;
export const SHARE_VIEW_MIN_VH = 8;
export const SHARE_VIEW_MAX_VH = 85;

const clampShareViewVh = (v: number) =>
  Math.min(SHARE_VIEW_MAX_VH, Math.max(SHARE_VIEW_MIN_VH, v));

const clampWidth = (w: number) => Math.min(SIDEBAR_MAX_WIDTH, Math.max(SIDEBAR_MIN_WIDTH, w));

interface LayoutState {
  sidebarWidth: number;
  sidebarMode: SidebarMode;
  panneau: PanneauId | null;
  panneaux: PanneauId[];
  positionsPanneaux: Partial<Record<PanneauId, ZonePanneau>>;
  panneauEnDeplacement: ModuleId | null;
  positionEspaces: ZonePanneau;
  largeurPanneau: number;
  largeurPanneauGauche: number;
  hauteurPanneauxBas: number;
  hauteurPanneauxHaut: number;
  shareViewMaxVh: number;
  setSidebarWidth: (raw: number) => void;
  setSidebarMode: (mode: SidebarMode) => void;
  toggleSidebar: () => void;
  resetSidebar: () => void;
  ouvrirPanneau: (id: PanneauId) => void;
  basculerPanneau: (id: PanneauId) => void;
  fermerPanneau: (id?: PanneauId) => void;
  deplacerPanneau: (id: PanneauId, zone: ZonePanneau, avant?: PanneauId) => void;
  ordonnerPanneau: (id: PanneauId, direction: -1 | 1) => void;
  commencerDeplacement: (id: ModuleId | null) => void;
  deplacerEspaces: (zone: ZonePanneau) => void;
  setLargeurPanneau: (px: number, zone?: ZonePanneau) => void;
  setShareViewMaxVh: (vh: number) => void;
  resetShareViewMaxVh: () => void;
}

/** Whitelist: neither obsolete fields nor actions imported from the storage. */
function preferences(persisted: unknown) {
  const s = (persisted && typeof persisted === "object" ? persisted : {}) as Partial<LayoutState>;
  const panneau = estPanneau(s.panneau) ? s.panneau : null;
  const panneaux = [...new Set(Array.isArray(s.panneaux) ? s.panneaux.filter(estPanneau) : panneau ? [panneau] : [])];
  if (panneau && !panneaux.includes(panneau)) panneaux.push(panneau);
  return {
    sidebarWidth: borne(s.sidebarWidth, SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH, SIDEBAR_DEFAULT_WIDTH),
    sidebarMode: SIDEBAR_MODE_CYCLE.includes(s.sidebarMode as SidebarMode) ? s.sidebarMode! : "full" as SidebarMode,
    panneau,
    panneaux,
    positionEspaces: ZONES_PANNEAUX.includes(s.positionEspaces as ZonePanneau) ? s.positionEspaces! : "bottom" as ZonePanneau,
    positionsPanneaux: Object.fromEntries(Object.entries(s.positionsPanneaux ?? {}).filter(([id, zone]) =>
      estPanneau(id) && ZONES_PANNEAUX.includes(zone))),
    largeurPanneau: largeurPanneau(s.largeurPanneau),
    largeurPanneauGauche: largeurPanneau(s.largeurPanneauGauche),
    hauteurPanneauxBas: borne(s.hauteurPanneauxBas, PANNEAUX_BAS_MIN_HEIGHT, PANNEAUX_BAS_MAX_HEIGHT, PANNEAUX_BAS_DEFAULT_HEIGHT),
    hauteurPanneauxHaut: borne(s.hauteurPanneauxHaut, PANNEAUX_BAS_MIN_HEIGHT, PANNEAUX_BAS_MAX_HEIGHT, PANNEAUX_BAS_DEFAULT_HEIGHT),
    shareViewMaxVh: borne(s.shareViewMaxVh, SHARE_VIEW_MIN_VH, SHARE_VIEW_MAX_VH, SHARE_VIEW_DEFAULT_VH),
  };
}

export const useLayoutStore = create<LayoutState>()(
  persist(
    (set) => ({
      ...preferences({}),
      panneauEnDeplacement: null,
      setSidebarWidth: (raw) =>
        set((s) => {
          if (s.sidebarMode === "hidden") return {};
          if (s.sidebarMode === "full") {
            if (raw < SIDEBAR_RAIL_SNAP_IN) return { sidebarMode: "rail" as SidebarMode };
            return { sidebarWidth: clampWidth(raw) };
          }
          // Rail mode: it takes a clear movement to the right to unfold.
          if (raw >= SIDEBAR_RAIL_SNAP_OUT) {
            return { sidebarMode: "full" as SidebarMode, sidebarWidth: clampWidth(raw) };
          }
          return {};
        }),
      setSidebarMode: (mode) => set({ sidebarMode: mode }),
      toggleSidebar: () =>
        set((s) => {
          const next = SIDEBAR_MODE_CYCLE[(SIDEBAR_MODE_CYCLE.indexOf(s.sidebarMode) + 1) % SIDEBAR_MODE_CYCLE.length];
          return { sidebarMode: next };
        }),
      resetSidebar: () => set({ sidebarMode: "full" as SidebarMode, sidebarWidth: SIDEBAR_DEFAULT_WIDTH }),
      ouvrirPanneau: (id) => set((s) => {
        const panneaux = s.panneaux.includes(id) ? s.panneaux : [...s.panneaux, id];
        persistSoundboardAtLaunch(panneaux.includes("soundboard"));
        return { panneau: id, panneaux };
      }),
      basculerPanneau: (id) => set((s) => {
        const ouvert = s.panneaux.includes(id);
        const panneaux = ouvert ? s.panneaux.filter((p) => p !== id) : [...s.panneaux, id];
        persistSoundboardAtLaunch(panneaux.includes("soundboard"));
        return { panneau: ouvert ? s.panneau === id ? null : s.panneau : id, panneaux };
      }),
      fermerPanneau: (id) => set((s) => {
        const cible = id ?? s.panneau;
        const panneaux = s.panneaux.filter((p) => p !== cible);
        persistSoundboardAtLaunch(panneaux.includes("soundboard"));
        return { panneau: s.panneau === cible ? null : s.panneau, panneaux };
      }),
      deplacerPanneau: (id, zone, avant) => set((s) => {
        if (!s.panneaux.includes(id) || !ZONES_PANNEAUX.includes(zone) || avant === id) return {};
        const panneaux = s.panneaux.filter((p) => p !== id);
        const index = avant ? panneaux.indexOf(avant) : -1;
        panneaux.splice(index < 0 ? panneaux.length : index, 0, id);
        return { panneaux, positionsPanneaux: { ...s.positionsPanneaux, [id]: zone }, panneauEnDeplacement: null };
      }),
      ordonnerPanneau: (id, direction) => set((s) => {
        const zone = s.positionsPanneaux[id] ?? "right";
        const voisins = s.panneaux.filter((p) => (s.positionsPanneaux[p] ?? "right") === zone);
        const index = voisins.indexOf(id);
        const voisin = voisins[index + direction];
        if (index < 0 || !voisin) return {};
        const panneaux = [...s.panneaux];
        const a = panneaux.indexOf(id), b = panneaux.indexOf(voisin);
        [panneaux[a], panneaux[b]] = [panneaux[b], panneaux[a]];
        return { panneaux };
      }),
      commencerDeplacement: (id) => set({ panneauEnDeplacement: id }),
      deplacerEspaces: (zone) => set(ZONES_PANNEAUX.includes(zone) ? { positionEspaces: zone, panneauEnDeplacement: null } : {}),
      setLargeurPanneau: (px, zone = "right") => set(zone === "bottom"
        ? { hauteurPanneauxBas: borne(px, PANNEAUX_BAS_MIN_HEIGHT, PANNEAUX_BAS_MAX_HEIGHT, PANNEAUX_BAS_DEFAULT_HEIGHT) }
        : zone === "top" ? { hauteurPanneauxHaut: borne(px, PANNEAUX_BAS_MIN_HEIGHT, PANNEAUX_BAS_MAX_HEIGHT, PANNEAUX_BAS_DEFAULT_HEIGHT) }
        : zone === "left" ? { largeurPanneauGauche: largeurPanneau(px) } : { largeurPanneau: largeurPanneau(px) }),
      setShareViewMaxVh: (vh) => set({ shareViewMaxVh: clampShareViewVh(vh) }),
      resetShareViewMaxVh: () => set({ shareViewMaxVh: SHARE_VIEW_DEFAULT_VH }),
    }),
    {
      name: "sion-layout",
      version: 8,
      partialize: (s) => preferences(s),
      merge: (saved, current) => ({ ...current, ...preferences(saved) }),
      migrate: (saved, version) => {
        const s = (saved && typeof saved === "object" ? saved : {}) as Record<string, unknown>;
        if (version >= 6) return preferences(s);
        const zones = s.dockZones as Partial<Record<ZonePanneau, { panels?: unknown[]; active?: unknown; size?: number }>> | undefined;
        const right = (s.dockZones as { right?: { active?: unknown; panels?: unknown[]; size?: number } } | undefined)?.right;
        const legacy = s.rightPanelWidths as Record<string, number> | undefined;
        const oldWidth = right?.size ?? s.rightPanelWidth ?? (legacy ? Math.max(...Object.values(legacy)) : undefined);
        const panneaux: PanneauId[] = [];
        const positionsPanneaux: Partial<Record<PanneauId, ZonePanneau>> = {};
        for (const zone of ZONES_PANNEAUX) {
          const liste = zones?.[zone]?.panels;
          if (!Array.isArray(liste)) continue;
          for (const id of liste.filter(estPanneau)) {
            if (panneaux.includes(id)) continue;
            panneaux.push(id);
            positionsPanneaux[id] = zone;
          }
        }
        return preferences({
          ...s,
          panneau: estPanneau(right?.active) ? right.active : Array.isArray(right?.panels) ? right.panels.find(estPanneau) ?? null : null,
          panneaux, positionsPanneaux,
          largeurPanneau: oldWidth,
          largeurPanneauGauche: zones?.left?.size,
          hauteurPanneauxBas: zones?.bottom?.size,
          hauteurPanneauxHaut: zones?.top?.size,
        });
      },
    },
  ),
);
