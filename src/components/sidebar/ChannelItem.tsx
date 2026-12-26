import { useEffect, useId, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import { SpeakerIcon, SpeakerOffIcon, MicIcon, HeadphoneIcon, CrownIcon, ShieldIcon, MessageBubbleIcon, SignalBarsIcon, PhoneIcon, LogoutIcon, HistoryIcon } from "../icons";
import { ChannelIcon } from "./ChannelIcon";
import { UserAvatar } from "./UserAvatar";
import { useAppStore, APP_SESSION_START_TS } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useLiveKitStore } from "../../stores/useLiveKitStore";
import { useAuthStore } from "../../stores/useAuthStore";
import { useSettingsStore } from "../../stores/useSettingsStore";
import { useVoiceChannel } from "../../hooks/useVoiceChannel";
import { useIsMobile } from "../../hooks/useIsMobile";
import { findAdminRoom } from "../../services/adminCommandService";
import * as matrixService from "../../services/matrixService";
import type { Channel, UserRole } from "../../types/matrix";
import { quitterSalon } from "../../services/quitterSalon";
import { MenuMessage } from "../chat/MenuMessage";
import { ConfirmationDepartSalon } from "./ConfirmationDepartSalon";
import { ConservationSalon } from "./ConservationSalon";
import * as cacheRust from "../../services/cacheRust";
import { appareilDeIdentite, estCetAppareil } from "../../utils/identiteVocale";
import { gestesMenuContextuel, STYLE_SANS_SELECTION } from "../../utils/menuContextuel";

function roleIcon(role: UserRole) {
  if (role === "admin") return <CrownIcon />;
  if (role === "mod") return <ShieldIcon />;
  return null;
}

function roleColor(role: UserRole): string {
  if (role === "admin") return "var(--color-orange)";
  if (role === "mod") return "var(--color-yellow)";
  return "var(--color-on-surface-variant)";
}

/**
 * Content of a mini avatar: the picture as an `<img>`, not as a CSS background.
 * A picture already loaded elsewhere in the page must be able to load again
 * (see repriseImages.ts); a CSS background that fails stays empty, without an
 * error event.
 */
/**
 * Someone muted for the user only (menu of the participant): shown in the list,
 * or one forgets it and believes that the person is silent.
 */
function CoupeePourMoi({ identite }: { identite: string }) {
  const { t } = useTranslation();
  const utilisateur = identite.match(/^(@[^:]+:[^:]+)/)?.[1] || identite;
  const coupee = useSettingsStore((s) => s.volumesParticipants[utilisateur]?.coupe ?? false);
  if (!coupee) return null;
  return (
    <span title={t("contextMenu.mutedForMe")} style={{ display: 'flex', color: 'var(--color-error)', flexShrink: 0 }}>
      <SpeakerOffIcon />
    </span>
  );
}

function ContenuMiniAvatar({ url, nom }: { url?: string; nom: string }) {
  if (!url) return <>{(Array.from(nom)[0] || '?').toUpperCase()}</>;
  return <img src={url} alt="" style={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }} />;
}

// Extract display name and avatar from LiveKit participant identity
function getParticipantInfo(identity: string, roomId: string | null, localUserId: string | null, localDeviceId: string | null, localDisplayName: string | null, localAvatarUrl: string | undefined) {
  // This device, not the user's other ones (computer and phone in the same
  // call): those are remote participants like the others.
  const isLocal = estCetAppareil(identity, localUserId, localDeviceId);

  if (isLocal && localDisplayName) {
    return { name: localDisplayName, avatarUrl: localAvatarUrl, isLocal: true };
  }

  // Extract Matrix user ID from identity (format: @user:server.com or @user:server.com:deviceId)
  const userIdMatch = identity.match(/^(@[^:]+:[^:]+)/);
  const userId = userIdMatch ? userIdMatch[1] : identity;

  if (roomId) {
    // Participants of the call and members of the room, held by the core.
    const vocal = cacheRust.salonsConnus().find((c) => c.id === roomId)?.voiceUsers?.find((u) => u.id === userId);
    if (vocal) return { name: vocal.name, avatarUrl: vocal.avatarUrl, isLocal: false };
    const membre = cacheRust.detailsSalon(roomId)?.membres.find((m) => m.userId === userId);
    if (membre) return { name: membre.displayName, avatarUrl: membre.avatarUrl ?? undefined, isLocal: false };
  }

  // Fallback: extract localpart from identity
  const localpart = identity.replace("@", "").split(":")[0].split(":")[0];
  return { name: localpart, avatarUrl: undefined, isLocal: false };
}

/** Direct room just opened, until the core publishes it. */
function discussionProvisoire(id: string, dmUserId: string, name: string): Channel {
  const maintenant = Date.now();
  return { id, name, hasVoice: false, voiceUsers: [], createdAt: maintenant, lastActivity: maintenant, isDM: true, dmUserId };
}

export function ChannelItem({ channel, compact = false }: { channel: Channel; compact?: boolean }) {
  const { t } = useTranslation();
  const activeChannel = useAppStore((s) => s.activeChannel);
  const connectedVoiceChannel = useAppStore((s) => s.connectedVoiceChannel);
  const setActiveChannel = useAppStore((s) => s.setActiveChannel);
  const loadRoomHistory = useMatrixStore((s) => s.loadRoomHistory);
  const currentUserId = useMatrixStore((s) => s.currentUserId);
  const liveKitParticipants = useLiveKitStore((s) => s.participants);
  const liveKitConnected = useLiveKitStore((s) => s.connected);
  const credentials = useAuthStore((s) => s.credentials);
  const matrixConnected = useMatrixStore((s) => s.connectionStatus);
  const isMuted = useAppStore((s) => s.isMuted);
  const isDeafened = useAppStore((s) => s.isDeafened);
  const setSidebarView = useSettingsStore((s) => s.setSidebarView);
  const { joinVoiceChannel, leaveVoiceChannel, hasLiveKitConfig } = useVoiceChannel();

  const isMobile = useIsMobile();
  const openUserContextMenu = useAppStore((s) => s.openUserContextMenu);
  const ouvrirProfil = (u: { id: string; name: string; avatarUrl?: string | null }) =>
    openUserContextMenu({ userId: u.id, userName: u.name, avatarUrl: u.avatarUrl ?? undefined, salon: channel.id });
  const [hoveredUserId, setHoveredUserId] = useState<string | null>(null);
  // The joined room always shows its participants; a click on the whole line
  // also lets one see who is in the other rooms.
  const [expandedVoice, setExpandedVoice] = useState(false);
  const participantsId = useId();

  const messages = useMatrixStore((s) => s.messages[channel.id]);
  const lastReadId = useAppStore((s) => s.lastReadMessageId[channel.id]);

  const unreadCount = useMemo(() => {
    if (!messages || messages.length === 0 || channel.id === findAdminRoom()) return 0;
    // Messages sent by the current user are always considered read — they shouldn't
    // bump the unread badge (e.g. sending a poke in a DM, or own messages echoed back).
    const isUnreadMsg = (m: { senderId?: string; ts?: number }) => !currentUserId || m.senderId !== currentUserId;
    // Session-start fallback: ignore pre-session history whose read state
    // we don't reliably know.
    const sessionFilter = (m: { ts?: number; senderId?: string }) =>
      (m.ts ?? 0) > APP_SESSION_START_TS && isUnreadMsg(m);

    if (!lastReadId) {
      // Channel never opened: count only messages that arrived this session.
      return messages.filter(sessionFilter).length;
    }
    const idx = messages.findIndex((m) => (m.eventId || String(m.id)) === lastReadId);
    if (idx === -1) {
      // lastReadId fell outside the loaded window (e.g. long-running channel).
      // We can't trust the full list — fall back to session-start filter.
      return messages.filter(sessionFilter).length;
    }
    return messages.slice(idx + 1).filter(isUnreadMsg).length;
  }, [messages, lastReadId, channel.id, currentUserId]);

  const isActive = activeChannel === channel.id;
  const isConnectedChannel = connectedVoiceChannel === channel.id;
  const voiceExpanded = isConnectedChannel || expandedVoice;

  const handleClick = async () => {
    setActiveChannel(channel.id, channel.hasVoice);
    loadRoomHistory(channel.id);
    if (!compact && channel.hasVoice && channel.voiceUsers.length > 0 && !isConnectedChannel) setExpandedVoice((v) => !v);
    // On mobile: single tap on voice channel joins it directly
    if (isMobile && channel.hasVoice && connectedVoiceChannel !== channel.id && hasLiveKitConfig) {
      try {
        await joinVoiceChannel(channel.id);
      } catch (err) {
        console.error("[Sion] Failed to join voice channel:", err);
      }
    }
  };

  const handleDoubleClick = async () => {
    if (!channel.hasVoice) return;
    if (connectedVoiceChannel !== channel.id && hasLiveKitConfig) {
      try {
        await joinVoiceChannel(channel.id);
      } catch (err) {
        console.error("[Sion] Failed to join voice channel:", err);
      }
    }
  };

  const handleDMClick = async (userId: string, userName: string) => {
    try {
      const roomId = await matrixService.createOrGetDMRoom(userId);
      const channels = useMatrixStore.getState().channels;
      const exists = channels.some((c) => c.id === roomId);
      setActiveChannel(roomId, false);
      setSidebarView("dm");
      if (!exists) {
        useMatrixStore.getState().setChannels([
          ...channels,
          discussionProvisoire(roomId, userId, userName),
        ]);
      }
    } catch (err) {
      console.error("[Sion] Failed to create/get DM room:", err);
    }
  };

  // Enrich LiveKit participants with Matrix display names and avatars
  // Filter by Matrix call.member events to avoid showing users from other channels
  // (the SFU may share the same LiveKit room across multiple Matrix rooms)
  const voiceUsers = useMemo(() => {
    if (!isConnectedChannel || !liveKitConnected) {
      return channel.voiceUsers;
    }

    const localUserId = credentials?.userId || null;
    // The names come from the core's cache, filled once connected.
    void matrixConnected;
    const localDisplayName = credentials?.displayName || null;
    const localAvatarUrl = credentials?.avatarUrl;

    // Build a set of user IDs that are actually in THIS room's MatrixRTC session
    const matrixMemberIds = new Set(channel.voiceUsers.map((u) => u.id));
    // Always include the local user (they may not yet appear in call.member events)
    if (localUserId) matrixMemberIds.add(localUserId);

    return liveKitParticipants
      .filter((p) => {
        // Extract the Matrix user ID from LiveKit identity (format: @user:server or @user:server:deviceId)
        const userIdMatch = p.identity.match(/^(@[^:]+:[^:]+)/);
        const userId = userIdMatch ? userIdMatch[1] : p.identity;
        return matrixMemberIds.has(userId);
      })
      .map((p) => {
        const info = getParticipantInfo(p.identity, channel.id, localUserId, credentials?.deviceId || null, localDisplayName, localAvatarUrl);
        const isSelf = info.isLocal;
        const muted = isSelf ? isMuted : p.isMuted;
        // Local: use the store (canonical truth). Remote: read the deafened
        // flag broadcast via LiveKit participant metadata.
        const deafened = isSelf ? isDeafened : p.isDeafened;
        // Phone or computer, per device: one can be connected from both
        // (`sion_platform` of the call.member events, relayed by voiceUsers).
        const userId = p.identity.match(/^(@[^:]+:[^:]+)/)?.[1] ?? p.identity;
        const appareil = appareilDeIdentite(p.identity);
        const mobile = isSelf || !!channel.voiceUsers.find((u) => u.id === userId)?.devices?.find((d) => d.id === appareil)?.mobile;
        return {
          id: p.identity,
          name: info.name,
          avatarUrl: info.avatarUrl || undefined,
          role: "user" as UserRole,
          speaking: muted ? false : p.isSpeaking,
          muted,
          deafened,
          connectionQuality: p.connectionQuality,
          playingSoundEmoji: p.playingSoundEmoji,
          mobile,
        };
      });
  }, [isConnectedChannel, liveKitConnected, liveKitParticipants, channel.id, channel.voiceUsers, credentials, isMuted, isDeafened, matrixConnected]);

  // Hover card (rail only): hovering an occupied voice room opens a comfortable
  // reading to the right of the rail: 36 px avatars (full UserAvatar:
  // speaking/soundboard rings, emoji badge), names, AFK/microphone badges,
  // right click → user menu. ~140 ms before opening so that it does not flash
  // when the pointer passes, ~240 ms of grace before closing to leave time to
  // go from the button to the card.
  const showHoverCard = compact && channel.hasVoice && voiceUsers.length > 0;
  const [hoverCard, setHoverCard] = useState<{ left: number; top: number } | null>(null);
  const hoverOpenTimerRef = useRef<number | null>(null);
  const hoverCloseTimerRef = useRef<number | null>(null);

  const openHoverCard = (e: React.MouseEvent<HTMLElement>) => {
    if (!showHoverCard) return;
    if (hoverCloseTimerRef.current) {
      window.clearTimeout(hoverCloseTimerRef.current);
      hoverCloseTimerRef.current = null;
    }
    if (hoverCard || hoverOpenTimerRef.current) return;
    const rect = e.currentTarget.getBoundingClientRect();
    hoverOpenTimerRef.current = window.setTimeout(() => {
      hoverOpenTimerRef.current = null;
      setHoverCard({ left: rect.right + 10, top: rect.top });
    }, 140);
  };

  const closeHoverCard = () => {
    if (hoverOpenTimerRef.current) {
      window.clearTimeout(hoverOpenTimerRef.current);
      hoverOpenTimerRef.current = null;
    }
    if (hoverCloseTimerRef.current) window.clearTimeout(hoverCloseTimerRef.current);
    hoverCloseTimerRef.current = window.setTimeout(() => {
      hoverCloseTimerRef.current = null;
      setHoverCard(null);
    }, 240);
  };

  // Cleanup: an unmount (change of room) must not leave an orphan timer doing a
  // ghost setState.
  useEffect(() => () => {
    if (hoverOpenTimerRef.current) window.clearTimeout(hoverOpenTimerRef.current);
    if (hoverCloseTimerRef.current) window.clearTimeout(hoverCloseTimerRef.current);
  }, []);

  // The same way to leave for text rooms, voice rooms and direct messages,
  // without admin rights.
  const boutonSalon = useRef<HTMLButtonElement>(null);
  const [ctxMenu, setCtxMenu] = useState<{ x: number; y: number } | null>(null);
  const [confirmerDepart, setConfirmerDepart] = useState(false);
  const [conservationOuverte, setConservationOuverte] = useState(false);
  const closeCtxMenu = (restoreFocus = false) => {
    setCtxMenu(null);
    if (restoreFocus) boutonSalon.current?.focus();
  };
  const handleLeave = async () => {
    if (useAppStore.getState().connectedVoiceChannel === channel.id) await leaveVoiceChannel(channel.id);
    await quitterSalon(channel);
  };

  return (
    <div>
      {/* M3 Navigation Drawer item */}
      <button
        ref={boutonSalon}
        aria-expanded={!compact && channel.hasVoice && voiceUsers.length > 0 ? voiceExpanded : undefined}
        aria-controls={!compact && channel.hasVoice && voiceUsers.length > 0 && voiceExpanded ? participantsId : undefined}
        onClick={handleClick}
        onDoubleClick={handleDoubleClick}
        onMouseEnter={openHoverCard}
        onMouseLeave={closeHoverCard}
        title={compact && !hoverCard
          ? (channel.hasVoice && voiceUsers.length > 0
              ? `${channel.name} — ${voiceUsers.map((u) => u.name).join(", ")}`
              : channel.name)
          : undefined}
        {...gestesMenuContextuel((x, y) => { setHoverCard(null); setCtxMenu({ x, y }); })}
        style={{
          ...STYLE_SANS_SELECTION,
          width: '100%',
          display: 'flex',
          alignItems: 'center',
          position: 'relative',
          // Rail: icon alone, centred (the name becomes a tooltip). The
          // occupied voice rooms get a row of avatars under the icon.
          gap: compact ? 0 : 10,
          justifyContent: compact ? 'center' : undefined,
          padding: compact ? (channel.hasVoice && voiceUsers.length > 0 ? '6px 0' : '9px 0') : '10px 16px',
          borderRadius: isMobile ? 28 : 12,
          border: 'none',
          cursor: 'pointer',
          fontSize: 13,
          fontWeight: isActive ? 600 : 500,
          fontFamily: 'inherit',
          textAlign: 'left' as const,
          transition: 'all 200ms cubic-bezier(0.2, 0, 0, 1)',
          background: isActive ? (isMobile ? 'var(--color-secondary-container)' : 'var(--color-surface-container-high)') : 'transparent',
          color: isActive ? (isMobile ? 'var(--color-on-secondary-container)' : 'var(--color-on-surface)') : 'var(--color-on-surface-variant)',
          letterSpacing: '0.01em',
        }}
      >
        {compact && channel.hasVoice && voiceUsers.length > 0 ? (
          // Rail + occupied voice room: the icon of the room sits above a row
          // of mini avatars (3 at most + "+N"): one sees who is there without
          // unfolding. Green ring on the speakers when connected to the room.
          <span style={{ display: 'flex', flexDirection: 'column', alignItems: 'center', gap: 3 }}>
            <ChannelIcon channel={channel} compact />
            <span style={{ display: 'flex', alignItems: 'center' }}>
              {voiceUsers.slice(0, 3).map((u, i) => {
                // Same states as the unfolded mode, adapted to 16 px:
                // - yellow ring during a soundboard sound (it wins over green,
                //   like UserAvatar), otherwise green ring of the speaker;
                // - AFK: darkened avatar + crossed headset badge in the corner.
                const ringColor = u.playingSoundEmoji
                  ? 'var(--color-yellow)'
                  : isConnectedChannel && u.speaking ? 'var(--color-green)' : null;
                const badge = u.playingSoundEmoji ? 'sound' : u.deafened ? 'afk' : u.muted ? 'muted' : null;
                return (
                  <span
                    key={u.id}
                    title={u.deafened ? `${u.name} — ${t("members.deafened")}` : u.muted ? `${u.name} — ${t("members.micMuted")}` : u.name}
                    style={{ position: 'relative', display: 'inline-flex', flexShrink: 0, marginLeft: i === 0 ? 0 : -7 }}
                  >
                    <span
                      style={{
                        width: 20, height: 20, borderRadius: '50%',
                        border: '2px solid var(--color-surface-container-low)',
                        background: 'var(--color-surface-container-highest)',
                        color: 'var(--color-on-surface)',
                        display: 'flex', alignItems: 'center', justifyContent: 'center',
                        fontSize: 9, fontWeight: 700, overflow: 'hidden',
                        opacity: u.deafened ? 0.55 : 1,
                        boxShadow: ringColor ? `0 0 0 2px ${ringColor}` : undefined,
                      }}
                    >
                      <ContenuMiniAvatar url={u.avatarUrl} nom={u.name} />
                    </span>
                    {badge === 'sound' && (
                      <span
                        aria-hidden
                        style={{
                          position: 'absolute', bottom: -4, right: -4, zIndex: 2,
                          width: 12, height: 12, borderRadius: '50%',
                          background: 'var(--color-surface-container-low)',
                          border: '1.5px solid var(--color-yellow)',
                          display: 'flex', alignItems: 'center', justifyContent: 'center',
                          fontSize: 8, lineHeight: 1, pointerEvents: 'none',
                        }}
                      >
                        {u.playingSoundEmoji}
                      </span>
                    )}
                    {(badge === 'afk' || badge === 'muted') && (
                      // Muted without AFK needs its badge here too: the rail has
                      // no room for the details of the wide list.
                      <span
                        aria-hidden
                        style={{
                          position: 'absolute', bottom: -4, right: -4, zIndex: 2,
                          width: 14, height: 14, borderRadius: '50%', overflow: 'hidden',
                          background: 'var(--color-surface-container-highest)',
                          border: '1.5px solid var(--color-surface-container-low)',
                          display: 'flex', alignItems: 'center', justifyContent: 'center',
                          pointerEvents: 'none',
                        }}
                      >
                        <span style={{ display: 'flex', transform: 'scale(0.6)' }}>
                          {badge === 'afk' ? <HeadphoneIcon muted /> : <MicIcon muted />}
                        </span>
                      </span>
                    )}
                  </span>
                );
              })}
              {voiceUsers.length > 3 && (
                <span
                  title={voiceUsers.slice(3).map((u) => u.name).join(", ")}
                  style={{
                    height: 20, minWidth: 20, padding: '0 3px', borderRadius: 999, flexShrink: 0,
                    marginLeft: -7, border: '2px solid var(--color-surface-container-low)',
                    background: 'var(--color-surface-container-highest)', color: 'var(--color-on-surface-variant)',
                    display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 9, fontWeight: 700,
                  }}
                >+{voiceUsers.length - 3}</span>
              )}
            </span>
          </span>
        ) : (
          <ChannelIcon channel={channel} compact={compact} />
        )}
        {!compact && (
        <span style={{ flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' as const }}>
          {channel.name}
        </span>
        )}
        {unreadCount > 0 && !isActive && (
          compact ? (
            <span style={{
              position: 'absolute', top: 4, right: 8,
              minWidth: 8, height: 8, borderRadius: 4,
              background: 'var(--color-error)',
            }} />
          ) : (
          <span style={{
            minWidth: 18, height: 18, padding: '0 5px',
            borderRadius: 9,
            background: 'var(--color-error)',
            color: 'var(--color-on-error)',
            fontSize: 10, fontWeight: 700,
            display: 'flex', alignItems: 'center', justifyContent: 'center',
            flexShrink: 0,
            lineHeight: 1,
          }}>
            {unreadCount > 99 ? '99+' : unreadCount}
          </span>
          )
        )}
        {channel.hasVoice && (
          compact ? (
            // The mini avatars above already carry the presence; with nobody in
            // the room, the speaker icon is enough.
            voiceUsers.length > 0 ? null : (
              <span style={{ position: 'absolute', bottom: 3, right: 8, display: 'flex', color: isConnectedChannel ? 'var(--color-green)' : 'var(--color-outline)' }}>
                <SpeakerIcon />
              </span>
            )
          ) : voiceUsers.length > 0 ? (
            <span style={{ display: 'flex', alignItems: 'center', flexShrink: 0 }} aria-hidden="true">
              {voiceUsers.slice(0, 3).map((u, i) => (
                <span
                  key={u.id}
                  style={{
                    width: 20, height: 20, borderRadius: '50%', flexShrink: 0,
                    marginLeft: i === 0 ? 0 : -7,
                    border: '2px solid var(--color-surface-container-low)',
                    background: 'var(--color-surface-container-highest)',
                    color: 'var(--color-on-surface)',
                    display: 'flex', alignItems: 'center', justifyContent: 'center',
                    fontSize: 9, fontWeight: 700, overflow: 'hidden',
                  }}
                >
                  <ContenuMiniAvatar url={u.avatarUrl} nom={u.name} />
                </span>
              ))}
              {voiceUsers.length > 3 && (
                <span style={{
                  height: 20, minWidth: 20, padding: '0 4px', borderRadius: 10, flexShrink: 0,
                  marginLeft: -7, border: '2px solid var(--color-surface-container-low)',
                  background: 'var(--color-surface-container-highest)', color: 'var(--color-on-surface-variant)',
                  display: 'flex', alignItems: 'center', justifyContent: 'center', fontSize: 9, fontWeight: 700,
                }}>+{voiceUsers.length - 3}</span>
              )}
            </span>
          ) : (
            <span style={{ display: 'flex', flexShrink: 0, color: isConnectedChannel ? 'var(--color-green)' : 'var(--color-outline)' }}>
              <SpeakerIcon />
            </span>
          )
        )}
        {!compact && channel.hasVoice && voiceUsers.length > 0 && (
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true"
            style={{ flexShrink: 0, transform: voiceExpanded ? 'rotate(0deg)' : 'rotate(-90deg)', transition: 'transform 150ms' }}>
            <polyline points="6 9 12 15 18 9" />
          </svg>
        )}
      </button>

      {/* Hover card of the rail (see `openHoverCard`): comfortable reading of who is
          there, 36 px avatars with their states, names, badges. The portal escapes the
          isolation of the bubble and the scrolling of the list. */}
      {hoverCard && showHoverCard && createPortal(
        <div
          className="sion-survol-salon"
          onMouseEnter={openHoverCard}
          onMouseLeave={closeHoverCard}
          style={{
            position: 'fixed',
            left: hoverCard.left,
            top: Math.max(8, Math.min(hoverCard.top, window.innerHeight - (68 + voiceUsers.length * 46 + 16))),
            zIndex: 300,
            background: 'var(--color-surface-container-high)',
            borderRadius: 16,
            padding: '10px 10px 8px 10px',
            minWidth: 208,
            maxWidth: 280,
            boxShadow: '0 8px 32px rgba(0,0,0,0.45)',
            display: 'flex',
            flexDirection: 'column',
            gap: 2,
          }}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '2px 6px 8px 6px' }}>
            <span style={{ display: 'flex', color: isConnectedChannel ? 'var(--color-green)' : 'var(--color-on-surface-variant)' }}>
              <SpeakerIcon />
            </span>
            <span style={{ fontSize: 13, fontWeight: 600, color: 'var(--color-on-surface)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
              {channel.name}
            </span>
            <span style={{ marginLeft: 'auto', fontSize: 11, color: 'var(--color-on-surface-variant)', flexShrink: 0 }}>
              {voiceUsers.length}
            </span>
          </div>
          {voiceUsers.map((u) => (
            <div
              key={u.id}
              {...gestesMenuContextuel(() => ouvrirProfil(u))}
              onClick={() => ouvrirProfil(u)}
              style={{ ...STYLE_SANS_SELECTION, display: 'flex', alignItems: 'center', gap: 10, padding: '5px 6px', borderRadius: 10, cursor: 'default' }}
            >
              <UserAvatar
                name={u.name}
                speaking={isConnectedChannel && u.speaking}
                size="md"
                avatarUrl={u.avatarUrl || undefined}
                playingSoundEmoji={isConnectedChannel ? u.playingSoundEmoji : undefined}
              />
              <span style={{ flex: 1, minWidth: 0, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', fontSize: 13, color: 'var(--color-on-surface)', opacity: u.deafened ? 0.6 : 1 }}>
                {u.name}
              </span>
              {(u.mobile ?? u.mobileOnly) && (
                <span title={t("members.onPhone")} style={{ display: 'flex', flexShrink: 0, color: 'var(--color-on-surface-variant)', opacity: 0.8 }}>
                  <PhoneIcon />
                </span>
              )}
              <span style={{ display: 'flex', alignItems: 'center', gap: 6, flexShrink: 0, opacity: 0.75 }}>
                {/* Same information as the unfolded list: role (crown/shield),
                    AFK badge, microphone, headset, network quality. */}
                {u.role !== "user" && (
                  <span style={{ display: 'flex', color: roleColor(u.role), flexShrink: 0 }}>{roleIcon(u.role)}</span>
                )}
                {u.deafened && (
                  <span style={{
                    fontSize: 9, fontWeight: 700, letterSpacing: '0.05em',
                    padding: '1px 5px', borderRadius: 6,
                    background: 'var(--color-surface-container)',
                    color: 'var(--color-on-surface-variant)',
                  }}>
                    {t("members.groups.afk")}
                  </span>
                )}
                <CoupeePourMoi identite={u.id} />
                {u.muted && !u.deafened && <MicIcon muted />}
                {u.deafened && <HeadphoneIcon muted />}
                {u.connectionQuality && u.connectionQuality !== "excellent" && u.connectionQuality !== "unknown" && (
                  <SignalBarsIcon quality={u.connectionQuality} size={12} />
                )}
              </span>
            </div>
          ))}
        </div>,
        document.body,
      )}

      {/* Voice users — full detail for your connected channel, or when you
          click another channel to peek at its occupants. Never in the
          rail: the names do not fit in 72px, the badge is enough. */}
      {!compact && channel.hasVoice && voiceUsers.length > 0 && voiceExpanded && (
        <div id={participantsId} style={{
          display: 'flex',
          flexDirection: 'column',
          marginTop: 2,
          marginBottom: 4,
          marginLeft: 36,
          paddingLeft: 12,
          borderLeft: '2px solid var(--color-outline-variant)',
        }}>
          {voiceUsers.map((u) => {
            const isSelf = currentUserId && (u.id === currentUserId || u.id.startsWith(currentUserId + ":"));
            return (
              <div
                key={u.id}
                {...gestesMenuContextuel(() => ouvrirProfil(u))}
                onClick={() => ouvrirProfil(u)}
                onMouseEnter={() => setHoveredUserId(u.id)}
                onMouseLeave={() => setHoveredUserId(null)}
                style={{
                  ...STYLE_SANS_SELECTION,
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                  padding: '5px 8px',
                  fontSize: 11,
                  borderRadius: 8,
                  cursor: 'default',
                }}
              >
                <UserAvatar name={u.name} speaking={isConnectedChannel && u.speaking} size="sm" avatarUrl={u.avatarUrl || undefined} playingSoundEmoji={isConnectedChannel ? u.playingSoundEmoji : undefined} />
                <span style={{ flex: 1, overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' as const, color: roleColor(u.role), fontWeight: u.role !== "user" ? 600 : 400, opacity: u.deafened ? 0.55 : 0.8 }}>
                  {u.name}
                </span>
                {(u.mobile ?? u.mobileOnly) && (
                  <span title={t("members.onPhone")} style={{ display: 'flex', flexShrink: 0, color: 'var(--color-on-surface-variant)', opacity: 0.7 }}>
                    <PhoneIcon size={11} />
                  </span>
                )}
                {u.deafened && (
                  <span
                    title={t("members.deafened")}
                    style={{
                      fontSize: 9,
                      fontWeight: 700,
                      letterSpacing: '0.05em',
                      padding: '1px 5px',
                      borderRadius: 6,
                      background: 'var(--color-surface-container-high)',
                      color: 'var(--color-on-surface-variant)',
                      flexShrink: 0,
                    }}
                  >
                    {t("members.groups.afk")}
                  </span>
                )}
                <span style={{ display: 'flex', gap: 4, alignItems: 'center', opacity: 0.5 }}>
                  {roleIcon(u.role)}
                  {/* Hide redundant mic/headphone icons when AFK badge already conveys the state */}
                  <CoupeePourMoi identite={u.id} />
                  {u.muted && !u.deafened && <MicIcon muted />}
                  {u.deafened && <HeadphoneIcon muted />}
                  {u.connectionQuality && u.connectionQuality !== "excellent" && u.connectionQuality !== "unknown" && (
                    <SignalBarsIcon quality={u.connectionQuality} size={12} />
                  )}
                  {!isSelf && hoveredUserId === u.id && (
                    <button
                      onClick={(e) => {
                        e.stopPropagation();
                        // Extract Matrix user ID from identity
                        const userIdMatch = u.id.match(/^(@[^:]+:[^:]+)/);
                        const userId = userIdMatch ? userIdMatch[1] : u.id;
                        handleDMClick(userId, u.name);
                      }}
                      title="DM"
                      style={{
                        background: 'none',
                        border: 'none',
                        cursor: 'pointer',
                        padding: 2,
                        color: 'var(--color-on-surface-variant)',
                        display: 'flex',
                        alignItems: 'center',
                        opacity: 1,
                      }}
                      onMouseEnter={(e) => (e.currentTarget.style.color = 'var(--color-accent)')}
                      onMouseLeave={(e) => (e.currentTarget.style.color = 'var(--color-on-surface-variant)')}
                    >
                      <MessageBubbleIcon />
                    </button>
                  )}
                </span>
              </div>
            );
          })}
        </div>
      )}

      {ctxMenu && <MenuMessage x={ctxMenu.x} y={ctxMenu.y} onClose={closeCtxMenu} actions={[{
        label: channel.isDM ? t("channels.leaveConversation")
          : t("channels.leave"),
        icon: <LogoutIcon />, tone: "error", action: () => setConfirmerDepart(true),
      }, ...(!channel.isDM && !channel.isSpace && !channel.isSoundboard ? [{
        label: t("conservation.title"), icon: <HistoryIcon />, action: () => setConservationOuverte(true),
      }] : [])]} />}
      {conservationOuverte && <ConservationSalon salonId={channel.id} onFermer={() => { setConservationOuverte(false); boutonSalon.current?.focus(); }} />}
      {confirmerDepart && <ConfirmationDepartSalon salon={channel} onConfirmer={handleLeave}
        onFermer={() => { setConfirmerDepart(false); boutonSalon.current?.focus(); }} />}
    </div>
  );
}
