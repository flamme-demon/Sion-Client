import { useEspacesStore } from "../../stores/useEspacesStore";
import { salonsDansEspace } from "../../utils/espaces";
import { useCompteurPanneau } from "../layout/panneauxCompteurs";
import { useContext, useEffect, useState, useMemo, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import type { MatrixPresence } from "../../types/matrix";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useLiveKitStore } from "../../stores/useLiveKitStore";
import { HeadphoneIcon } from "../icons";
import { getMemberPowerLevel } from "../../services/matrixService";
import { UserAvatar } from "../sidebar/UserAvatar";
import { ListeMembres } from "./ListeMembres";
import { RecherchePanneau } from "./RecherchePanneau";
import { RechercheEntetePanneau } from "../layout/RechercheEntetePanneau";
import * as cacheRust from "../../services/cacheRust";
import { getRoomMembers } from "../../services/matrixService";
import { gestesMenuContextuel, STYLE_SANS_SELECTION } from "../../utils/menuContextuel";
import "./MemberPanel.css";

type Role = "admin" | "moderator" | "user";
type Group = "voice" | "online" | "afk" | "offline";

interface Entry {
  userId: string;
  displayName: string;
  avatarUrl: string | null;
  role: Role;
  pl: number;
  presence?: MatrixPresence;
}

function plToRole(pl: number): Role {
  if (pl >= 100) return "admin";
  if (pl >= 50) return "moderator";
  return "user";
}

const normaliserRecherche = (texte: string) => texte.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

/**
 * List of the members of the current room; the title and the closing belong to
 * the side panel or the mobile sheet.
 */
export function MemberPanel() {
  const { t } = useTranslation();
  const enteteRecherche = useContext(RechercheEntetePanneau);
  const activeChannel = useAppStore((s) => s.activeChannel);
  const openUserContextMenu = useAppStore((s) => s.openUserContextMenu);
  const ouvrirProfil = (e: { userId: string; displayName: string; avatarUrl: string | null }) =>
    openUserContextMenu({ userId: e.userId, userName: e.displayName, avatarUrl: e.avatarUrl ?? undefined });
  const channels = useMatrixStore((s) => s.channels);
  const channel = channels.find((c) => c.id === activeChannel);
  const espaceActif = useEspacesStore((s) => s.espaceActif);
  const hierarchies = useEspacesStore((s) => s.hierarchies);
  const salonMembres = channel?.isDM ? activeChannel : espaceActif ?? activeChannel;
  const [recherche, setRecherche] = useState({ salon: salonMembres, valeur: "" });
  if (recherche.salon !== salonMembres) setRecherche({ salon: salonMembres, valeur: "" });
  const texteRecherche = recherche.salon === salonMembres ? recherche.valeur : "";
  const filtre = normaliserRecherche(texteRecherche.trim());
  // An answer of the core that arrived in the cache triggers a redraw.
  const versionCache = useMatrixStore((s) => s.pinnedVersion);
  const connected = useMatrixStore((s) => s.connectionStatus === "connected");
  const voiceConnected = useLiveKitStore((s) => s.connected);
  const participants = useLiveKitStore((s) => s.participants);
  const connectedVoiceChannel = useAppStore((s) => s.connectedVoiceChannel);

  // The calls visible in all the rooms, even without joining them.
  const voiceMembers = useMemo(() => {
    const appareils = new Map<string, { sourdines: boolean[]; salons: Map<string, string> }>();
    for (const c of (espaceActif ? salonsDansEspace(channels, espaceActif, hierarchies) : channels).filter((c) => c.hasVoice)) {
      for (const u of c.voiceUsers) {
        const sourdines = u.devices?.length ? u.devices.map((d) => d.deafened) : [u.deafened];
        const vocal = appareils.get(u.id) ?? { sourdines: [], salons: new Map<string, string>() };
        vocal.sourdines.push(...sourdines);
        vocal.salons.set(c.id, c.name);
        appareils.set(u.id, vocal);
      }
    }
    // A phone still listening avoids calling the account AFK only because the
    // PC is deafened.
    return new Map([...appareils].map(([id, vocal]) => [id, {
      group: vocal.sourdines.every(Boolean) ? "afk" as const : "voice" as const,
      salons: vocal.salons,
    }]));
  }, [channels, espaceActif, hierarchies]);

  // Refresh list on Matrix state events (member joins/leaves, power level changes)
  useEffect(() => {
    if (!salonMembres) return;
    // No room events here: the members are asked of the core again as long as
    // the panel is open (their arrival triggers a redraw).
    cacheRust.oublierDetails(salonMembres);
    const minuterie = setInterval(() => cacheRust.oublierDetails(salonMembres), 15_000);
    return () => clearInterval(minuterie);
  }, [salonMembres]);

  const entries = useMemo<Entry[]>(() => {
    void versionCache;
    if (!salonMembres) return [];
    return getRoomMembers(salonMembres)
      .map((m) => {
        const pl = m.powerLevel ?? getMemberPowerLevel(salonMembres, m.userId);
        return { ...m, role: plToRole(pl), pl };
      })
      .sort((a, b) => (a.pl !== b.pl ? b.pl - a.pl : a.displayName.localeCompare(b.displayName)));
  }, [salonMembres, versionCache]);

  useCompteurPanneau("members", entries.length);

  const membresFiltres = useMemo(() => filtre ? entries.filter((e) =>
    normaliserRecherche(e.displayName).includes(filtre) || normaliserRecherche(e.userId).includes(filtre)) : entries,
  [entries, filtre]);

  if (!activeChannel || channel?.isDM) return null;

  const groupOf = (e: Entry): Group => {
    const vocal = connected ? voiceMembers.get(e.userId) : undefined;
    if (vocal) return vocal.group;
    // "unavailable" is still connected to Matrix; AFK means that a member in a
    // voice room is deafened, not that their Matrix account is idle.
    if (connected && (e.presence === "online" || e.presence === "unavailable")) return "online";
    return "offline";
  };
  const sections = (["voice", "online", "afk", "offline"] as const)
    .map((group) => ({ group, entries: membresFiltres.filter((e) => groupOf(e) === group) }));
  const groupLabel = (group: Group) => t(`members.groups.${group}`);
  const champRecherche = <div className="sion-membres-recherche">
    <RecherchePanneau valeur={texteRecherche} onChange={(valeur) => setRecherche({ salon: salonMembres, valeur })}
      libelle={t("members.search")}
      effacer={t("members.clearSearch")} />
  </div>;

  return (
    <div className="sion-membres">
      {enteteRecherche ? createPortal(champRecherche, enteteRecherche) : champRecherche}
      {/* A new filter starts from the beginning, even after scrolling far in a long list. */}
      <div key={`${salonMembres}:${filtre}`} className="sion-membres-groupes" style={{
        "--sion-membres-colonnes": sections.map((sec) => sec.entries.length
          ? `minmax(170px, ${Math.min(4, sec.entries.length)}fr)` : "max-content").join(" "),
      } as CSSProperties}>
        {filtre && membresFiltres.length === 0 ? <p className="sion-membres-vide" role="status">
          {t("members.noResults")}
        </p> : sections.map((sec) => (
          <section key={sec.group} className="sion-membres-groupe" aria-label={groupLabel(sec.group)}>
            <div className="sion-membres-groupe-titre">
              {groupLabel(sec.group)} — {sec.entries.length}
            </div>
            <ListeMembres elements={sec.entries} render={(e) => {
              const vocal = connected ? voiceMembers.get(e.userId) : undefined;
              const salons = vocal ? [...vocal.salons.values()].join(", ") : "";
              const speaking = sec.group === "voice" && voiceConnected && !!connectedVoiceChannel &&
                vocal?.salons.has(connectedVoiceChannel) && participants.some((p) =>
                  (p.identity === e.userId || p.identity.startsWith(e.userId + ":")) && p.isSpeaking && !p.isMuted && !p.isDeafened);
              // Being in a voice room proves the connection even if Matrix announces
              // no presence.
              const presence = sec.group !== "offline" ? "online" : connected && e.presence === "offline" ? "offline" : undefined;
              return (
              <div
                key={e.userId}
                className="sion-membre"
                title={[e.displayName, salons, groupLabel(sec.group)].filter(Boolean).join(" — ")}
                {...gestesMenuContextuel(() => ouvrirProfil(e))}
                onClick={() => ouvrirProfil(e)}
                style={STYLE_SANS_SELECTION}
              >
                <UserAvatar className="sion-membre-avatar" name={e.displayName} size="md" speaking={false} avatarUrl={e.avatarUrl || undefined}
                  presence={presence}
                  presenceLabel={presence ? groupLabel(presence) : undefined} />
                <div className="sion-membre-identite" style={{ flex: 1, minWidth: 0 }}>
                  <span className="sion-membre-nom" style={{
                    display: 'block',
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                    color: e.role === "admin" ? 'var(--color-primary)' : e.role === "moderator" ? 'var(--color-tertiary)' : 'var(--color-on-surface)',
                    fontWeight: e.role !== "user" ? 600 : 400,
                  }}>
                    {e.displayName}
                  </span>
                  {salons && <span className="sion-membre-salon" title={salons}>{salons}</span>}
                  {sec.group === "offline" && (!connected || !e.presence) && (
                    <span className="sion-membre-presence-inconnue">
                      {t("members.presenceUnknown")}
                    </span>
                  )}
                </div>
                {sec.group === "afk" && (
                  <span className="sion-membre-afk" role="img" aria-label={groupLabel("afk")} title={t("members.deafened")}>
                    <HeadphoneIcon muted />
                  </span>
                )}
                {sec.group === "voice" && (
                  <span className={`sion-membre-onde${speaking ? " sion-membre-onde--parle" : ""}`} role="img" aria-label={groupLabel("voice")} title={groupLabel("voice")}>
                    <i /><i /><i /><i />
                  </span>
                )}
              </div>
              );
            }} />
          </section>
        ))}
      </div>
    </div>
  );
}
