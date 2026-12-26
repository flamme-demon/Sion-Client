import { OngletsPanneaux } from "./OngletsPanneaux";
import { useRef, useState, useEffect } from "react";
import { useTranslation } from "react-i18next";
import { PencilIcon, FileIcon, HashIcon, ArrowLeftIcon, UserAddIcon, UsersIcon, PinIcon, SoundboardIcon, MemeboardIcon } from "../icons";
import { CameraButton } from "./CameraControls";
import { ChannelIcon } from "../sidebar/ChannelIcon";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { usePendingUsersStore } from "../../stores/usePendingUsersStore";
import { useIsMobile } from "../../hooks/useIsMobile";
import * as matrixService from "../../services/matrixService";
import { useLiveKitStore } from "../../stores/useLiveKitStore";

// Heavy dialog (share options) kept out of the startup chunk (memory): it only
// appears when "Share" is clicked.
import { useLayoutStore, type PanneauId } from "../../stores/useLayoutStore";
import { estMembre, monId, regleAcces } from "../../services/vueSalon";
import { ActionsModale, BoutonModale, ChampModale, ChoixModale, Modale } from "../Modale";

function buildWavePath(amplitude: number, phase: number): string {
  if (amplitude < 0.01) return "M0,10 L400,10";
  // Boost small values: sqrt gives more visible movement at low levels
  const boosted = Math.sqrt(Math.min(amplitude, 1));
  const a = boosted * 9; // max deflection ±9 from center (in 20px height)
  const points: string[] = [`M0,10`];
  for (let i = 0; i < 8; i++) {
    const x1 = i * 50 + 25;
    const x2 = (i + 1) * 50;
    const dir = Math.sin(phase + i * 0.8);
    const cy = 10 + dir * a;
    points.push(`Q${x1},${cy} ${x2},10`);
  }
  return points.join(" ");
}

function VoiceWaveBar() {
  const pathRef = useRef<SVGPathElement>(null);
  const rafRef = useRef<number>(0);
  const phaseRef = useRef(0);
  const smoothLevel = useRef(0);
  // The Rust engine pushes levels and speaking states into the store; the rAF
  // reads the latest list without a React re-render.
  const participantsRef = useRef(useLiveKitStore.getState().participants);
  useEffect(() => useLiveKitStore.subscribe((s) => { participantsRef.current = s.participants; }), []);

  useEffect(() => {
    let running = true;
    const tick = () => {
      if (!running) return;
      let level = 0;
      for (const p of participantsRef.current) {
        // Check isSpeaking flags + audioLevel
        if (p.isSpeaking) {
          level = Math.max(level, p.audioLevel ?? 0, 0.5);
        } else if ((p.audioLevel ?? 0) > 0.01) {
          level = Math.max(level, p.audioLevel ?? 0);
        }
      }
      // Smooth: fast attack, slow release
      if (level > smoothLevel.current) {
        smoothLevel.current = level;
      } else {
        smoothLevel.current *= 0.92;
      }
      phaseRef.current += 0.06 + smoothLevel.current * 0.15;
      const path = buildWavePath(smoothLevel.current, phaseRef.current);
      if (pathRef.current) {
        pathRef.current.setAttribute("d", path);
      }
      rafRef.current = requestAnimationFrame(tick);
    };
    rafRef.current = requestAnimationFrame(tick);
    return () => { running = false; cancelAnimationFrame(rafRef.current); };
  }, []);

  return (
    <div style={{ height: 20, overflow: 'hidden', background: 'transparent' }}>
      <svg
        viewBox="0 0 400 20"
        preserveAspectRatio="none"
        style={{ width: '100%', height: '100%', display: 'block' }}
      >
        <path
          ref={pathRef}
          d="M0,10 L400,10"
          fill="none"
          stroke="var(--color-green)"
          strokeWidth="2.5"
          strokeLinecap="round"
        />
      </svg>
    </div>
  );
}

export function ChatHeader() {
  const { t } = useTranslation();
  const activeChannel = useAppStore((s) => s.activeChannel);
  const connectedVoice = useAppStore((s) => s.connectedVoiceChannel);
  const setMobileView = useAppStore((s) => s.setMobileView);
  const channels = useMatrixStore((s) => s.channels);
  const isMobile = useIsMobile();
  // Open dock panels (right or bottom area): the toggles of the header light up
  // when their panel is open somewhere.
  const panneau = useLayoutStore((s) => s.panneau);
  const panneaux = useLayoutStore((s) => s.panneaux);
  const panelOpen = (id: PanneauId) => isMobile ? panneau === id : panneaux.includes(id);
  const basculerPanneau = (id: PanneauId) => {
    const s = useLayoutStore.getState();
    if (isMobile && panneau !== id) s.ouvrirPanneau(id);
    else s.basculerPanneau(id);
  };

  const channel = channels.find((c) => c.id === activeChannel);
  const channelName = channel?.name || "general";

  const [plusActions, setPlusActions] = useState(false);
  const plusRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!plusActions) return;
    const fermer = (e: MouseEvent) => { if (!plusRef.current?.contains(e.target as Node)) setPlusActions(false); };
    document.addEventListener("mousedown", fermer);
    return () => document.removeEventListener("mousedown", fermer);
  }, [plusActions]);

  const [showEditModal, setShowEditModal] = useState(false);
  const [editName, setEditName] = useState("");
  const [editTopic, setEditTopic] = useState("");
  const [saving, setSaving] = useState(false);
  const [avatarPreview, setAvatarPreview] = useState<string | null>(null);
  // Object URL of the preview, outside the React state: revoking is a side
  // effect, and an updater function is called twice in strict mode; it would
  // create one URL too many at each file choice.
  const avatarPreviewUrl = useRef<string | null>(null);
  const remplacerApercuAvatar = (fichier: File | null) => {
    if (avatarPreviewUrl.current) URL.revokeObjectURL(avatarPreviewUrl.current);
    avatarPreviewUrl.current = fichier ? URL.createObjectURL(fichier) : null;
    setAvatarPreview(avatarPreviewUrl.current);
  };
  // The last preview lives until the unmount: otherwise it held the whole file
  // for the rest of the session.
  useEffect(() => () => {
    if (avatarPreviewUrl.current) URL.revokeObjectURL(avatarPreviewUrl.current);
  }, []);
  const avatarInputRef = useRef<HTMLInputElement>(null);
  const [editJoinRule, setEditJoinRule] = useState<"public" | "invite">("public");
  const [showInviteModal, setShowInviteModal] = useState(false);
  const [inviteLoading, setInviteLoading] = useState<string | null>(null);
  const [serverUsers, setServerUsers] = useState<string[]>([]);
  const knownUserIds = usePendingUsersStore((s) => s._knownUserIds);

  const canEdit = activeChannel
    ? matrixService.getUserPowerLevel(activeChannel) >= matrixService.getStatePowerLevel(activeChannel)
    : false;

  const canInvite = activeChannel
    ? matrixService.getUserPowerLevel(activeChannel) >= matrixService.getInvitePowerLevel(activeChannel)
    : false;

  const isInviteOnly = (() => {
    if (!activeChannel) return false;
    return regleAcces(activeChannel) === "invite";
  })();

  const openEditModal = () => {
    setEditName(channel?.name || "");
    setEditTopic(channel?.topic || "");
    remplacerApercuAvatar(null);
    // Read the current join_rule
    if (activeChannel) {
      setEditJoinRule(regleAcces(activeChannel) === "invite" ? "invite" : "public");
    }
    setShowEditModal(true);
  };

  const handleAvatarPick = async (file: File) => {
    if (!activeChannel) return;
    remplacerApercuAvatar(file);
    try {
      await matrixService.setRoomAvatar(activeChannel, file);
    } catch (err) {
      console.error("[Sion] Failed to set avatar:", err);
      remplacerApercuAvatar(null);
    }
  };

  const handleSaveEdit = async () => {
    if (saving || !activeChannel) return;
    setSaving(true);
    try {
      if (editName.trim() && editName.trim() !== channel?.name) {
        await matrixService.setRoomName(activeChannel, editName.trim());
      }
      if (editTopic !== (channel?.topic || "")) {
        await matrixService.setRoomTopic(activeChannel, editTopic);
      }
      // Save the join rule
      const currentJr = regleAcces(activeChannel);
      if (editJoinRule !== currentJr) {
        await matrixService.setRoomJoinRule(activeChannel, editJoinRule);
      }
      setShowEditModal(false);
    } catch (err) {
      console.error("[Sion] Failed to edit channel:", err);
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      {isMobile ? (<>
      {/* M3 Top App Bar */}
      <div style={{
        height: 56,
        minHeight: 56,
        background: 'var(--color-surface-container)',
        display: 'flex',
        alignItems: 'center',
        padding: '0 12px',
        justifyContent: 'space-between',
      }}>
        <div style={{ display: 'flex', alignItems: 'center', gap: 8, minWidth: 0 }}>
          <button
            onClick={() => setMobileView("channels")}
            style={{
              padding: 8,
              borderRadius: 12,
              border: 'none',
              cursor: 'pointer',
              background: 'transparent',
              color: 'var(--color-on-surface)',
              display: 'flex',
              alignItems: 'center',
              flexShrink: 0,
            }}
          >
            <ArrowLeftIcon />
          </button>
          <ChannelIcon channel={channel} />
          <span style={{ fontWeight: 600, fontSize: 15, color: 'var(--color-on-surface)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{channelName}</span>

        </div>
        <div className="sion-chat-mobile-panneaux">
          {([
            ["transcript", "transcript.title", <FileIcon key="t" />, !channel?.isDM && !!channel?.hasVoice],
            ["members", "members.title", <UsersIcon key="m" />, !!channel && !channel.isDM],
            ["soundboard", "soundboard.title", <SoundboardIcon key="s" />, !!connectedVoice],
            ["memeboard", "memeboard.title", <MemeboardIcon key="b" />, !!connectedVoice],
          ] as const).map(([id, titre, icone, visible]) => visible && (
            <button type="button" key={id} aria-label={t(titre)} title={t(titre)} aria-pressed={panelOpen(id)} onClick={() => basculerPanneau(id)}>{icone}</button>
          ))}
        </div>
      </div>
      </>) : (
        <div className="sion-chat-header">
          <div className="sion-chat-salon"><ChannelIcon channel={channel} /><span title={channelName}>{channelName}</span></div>
          <OngletsPanneaux salonVocal={!!channel?.hasVoice || !!connectedVoice} />
          <div className="sion-chat-actions">
            <button type="button" aria-label={t("chat.pinnedList")} title={t("chat.pinnedList")} aria-pressed={panelOpen("pinned")} onClick={() => basculerPanneau("pinned")}><PinIcon filled /></button>
            {!channel?.isDM && <button type="button" aria-label={t("members.title")} title={t("members.title")} aria-pressed={panelOpen("members")} onClick={() => basculerPanneau("members")}><UsersIcon /></button>}
            {connectedVoice && <CameraButton />}
            {!channel?.isDM && (canEdit || (canInvite && isInviteOnly)) && <div ref={plusRef} style={{ position: 'relative' }} onKeyDown={(e) => { if (e.key === 'Escape') { setPlusActions(false); (plusRef.current?.querySelector('button') as HTMLButtonElement)?.focus(); } }}>
              <button type="button" aria-label={t("chat.more")} title={t("chat.more")} aria-expanded={plusActions} aria-haspopup="true" onClick={() => setPlusActions((v) => !v)}>⋯</button>
              {plusActions && <div className="sion-chat-plus">
                {canEdit && !channel?.isDM && <button type="button" onClick={() => { setPlusActions(false); openEditModal(); }}><PencilIcon />{t("channels.settings")}</button>}
                {canInvite && isInviteOnly && !channel?.isDM && <button type="button" onClick={() => { setPlusActions(false); setServerUsers([...knownUserIds].filter((id) => id !== monId()).sort()); setShowInviteModal(true); }}><UserAddIcon />{t("channels.inviteUser")}</button>}
              </div>}
            </div>}
          </div>
        </div>
      )}

      {isMobile && connectedVoice && <VoiceWaveBar />}

      {showEditModal && (
        <Modale titre={t("channels.settings")} onFermer={() => setShowEditModal(false)} largeur={400} serree={isMobile}>
          <label style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginBottom: 6, display: 'block' }}>
            {t("channels.editName")}
          </label>
          <ChampModale
            value={editName}
            onChange={(e) => setEditName(e.target.value)}
            autoFocus
          />
          <label style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginBottom: 6, display: 'block' }}>
            {t("channels.editTopic")}
          </label>
          <ChampModale
            value={editTopic}
            onChange={(e) => setEditTopic(e.target.value)}
          />
          <label style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginBottom: 6, display: 'block' }}>
            {t("channels.accessLabel")}
          </label>
          <div style={{ display: 'flex', gap: 8, marginBottom: 16 }}>
            <ChoixModale actif={editJoinRule === "public"} onClick={() => setEditJoinRule("public")}>{t("channels.accessPublic")}</ChoixModale>
            <ChoixModale actif={editJoinRule === "invite"} onClick={() => setEditJoinRule("invite")}>{t("channels.accessInvite")}</ChoixModale>
          </div>
          <label style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginBottom: 8, display: 'block' }}>
            {t("channels.editAvatar")}
          </label>
          <div style={{ display: 'flex', justifyContent: 'center', marginBottom: 20 }}>
            <button
              type="button"
              onClick={() => avatarInputRef.current?.click()}
              style={{
                position: 'relative',
                width: 64,
                height: 64,
                borderRadius: '50%',
                border: '2px dashed var(--color-outline-variant)',
                background: 'var(--color-surface-container-high)',
                cursor: 'pointer',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                overflow: 'hidden',
                padding: 0,
                transition: 'border-color 200ms, background 200ms',
              }}
            >
              {(avatarPreview || channel?.icon) ? (
                <img
                  src={avatarPreview || channel?.icon}
                  alt=""
                  style={{ width: '100%', height: '100%', objectFit: 'cover' }}
                />
              ) : (
                <HashIcon style={{ width: 24, height: 24, color: 'var(--color-on-surface-variant)' }} />
              )}
              {/* Pencil badge */}
              <div style={{
                position: 'absolute',
                bottom: 0,
                right: 0,
                width: 22,
                height: 22,
                borderRadius: '50%',
                background: 'var(--color-primary)',
                display: 'flex',
                alignItems: 'center',
                justifyContent: 'center',
                border: '2px solid var(--color-surface-container)',
              }}>
                <PencilIcon style={{ width: 12, height: 12, color: 'var(--color-on-primary)' }} />
              </div>
            </button>
            <input
              ref={avatarInputRef}
              type="file"
              accept="image/*"
              style={{ display: 'none' }}
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (file) handleAvatarPick(file);
              }}
            />
          </div>
          <ActionsModale>
            <BoutonModale onClick={() => setShowEditModal(false)}>
              {t("common.cancel")}
            </BoutonModale>
            <BoutonModale ton="principal" onClick={handleSaveEdit} disabled={saving}>
              {t("common.save")}
            </BoutonModale>
          </ActionsModale>
        </Modale>
      )}

      {showInviteModal && activeChannel && (
        <Modale titre={t("channels.inviteUser")} onFermer={() => setShowInviteModal(false)} largeur={400} hauteurMax="60vh" zIndex={10000}>
          <div style={{ overflow: 'auto', flex: 1, display: 'flex', flexDirection: 'column', gap: 4 }}>
            {serverUsers.length === 0 ? (
              <div style={{ padding: 20, textAlign: 'center', color: 'var(--color-outline)', fontSize: 13 }}>
                {t("admin.activeUsers.none")}
              </div>
            ) : serverUsers.map((userId) => {
              const name = userId.match(/^@([^:]+):/)?.[1] || userId;
              // Check whether already a member
              const alreadyMember = activeChannel ? estMembre(activeChannel, userId) : false;
              return (
                <div
                  key={userId}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    justifyContent: 'space-between',
                    padding: '8px 12px',
                    borderRadius: 12,
                    background: 'var(--color-surface-container-high)',
                  }}
                >
                  <div style={{ minWidth: 0, flex: 1 }}>
                    <div style={{ fontSize: 13, fontWeight: 500, color: 'var(--color-on-surface)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                      {name}
                    </div>
                  </div>
                  <button
                    onClick={async () => {
                      if (alreadyMember || inviteLoading === userId) return;
                      setInviteLoading(userId);
                      try {
                        await matrixService.inviteUser(activeChannel, userId);
                        // Refresh the list to show the status
                        setServerUsers((prev) => [...prev]);
                      } catch (err) {
                        console.error("[Sion] Failed to invite:", err);
                      } finally {
                        setInviteLoading(null);
                      }
                    }}
                    disabled={!!alreadyMember || inviteLoading === userId}
                    style={{
                      padding: '6px 14px',
                      borderRadius: 16,
                      border: 'none',
                      cursor: alreadyMember ? 'default' : inviteLoading === userId ? 'not-allowed' : 'pointer',
                      fontSize: 12,
                      fontWeight: 500,
                      fontFamily: 'inherit',
                      flexShrink: 0,
                      marginLeft: 8,
                      background: alreadyMember ? 'transparent' : 'var(--color-primary-container)',
                      color: alreadyMember ? 'var(--color-outline)' : 'var(--color-on-primary-container)',
                      opacity: inviteLoading === userId ? 0.5 : 1,
                    }}
                  >
                    {alreadyMember ? t("channels.alreadyMember") : t("channels.invite")}
                  </button>
                </div>
              );
            })}
          </div>
          <ActionsModale style={{ marginTop: 16 }}>
            <BoutonModale onClick={() => setShowInviteModal(false)}>
              {t("common.cancel")}
            </BoutonModale>
          </ActionsModale>
        </Modale>
      )}

    </>
  );
}
