import { useState, useEffect, useCallback } from "react";
import { useTranslation } from "react-i18next";
import * as matrixService from "../../services/matrixService";
import * as cacheRust from "../../services/cacheRust";
import { adminsServeur } from "../../services/matrixCore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { sendAdminCommand, findAdminRoom, forcerEntree } from "../../services/adminCommandService";
import { GestionSalonsServeur } from "./GestionSalonsServeur";
import { PlusIcon, ServerIcon, ShieldIcon } from "../icons";
import { ActionsModale, BoutonModale, ChampModale, ChoixModale, Modale } from "../Modale";

export function AdminActions({ onDialogueChange }: { onDialogueChange?: (ouvert: boolean) => void }) {
  const { t } = useTranslation();
  const [showCreateModal, setShowCreateModal] = useState(false);
  const [newChannelName, setNewChannelName] = useState("");
  const [newChannelIsVoice, setNewChannelIsVoice] = useState(false);
  const [newChannelIsPublic, setNewChannelIsPublic] = useState(true);
  const [newChannelEncrypted, setNewChannelEncrypted] = useState(false);
  const [creating, setCreating] = useState(false);
  const [showRoomManager, setShowRoomManager] = useState(false);

  // Permissions modal state
  const [showPermissions, setShowPermissions] = useState(false);
  const [permUsers, setPermUsers] = useState<{ userId: string; isAdmin: boolean }[]>([]);
  const [permLoading, setPermLoading] = useState(false);
  const [permAction, setPermAction] = useState<string | null>(null);
  useEffect(() => { onDialogueChange?.(showCreateModal || showPermissions || showRoomManager); }, [onDialogueChange, showCreateModal, showPermissions, showRoomManager]);
  // Load users + detect admin status for permissions modal
  const loadPermUsers = useCallback(async () => {
    setPermLoading(true);
    // Local users of all the joined rooms, and administrators of the server
    // (level ≥ 100 in the administration room), through the core.
    try {
      const moi = useMatrixStore.getState().currentUserId ?? "";
      const domaine = moi.split(":")[1] ?? "";
      const connus = new Set<string>();
      for (const salon of cacheRust.salonsConnus()) {
        const d = await cacheRust.detailsFrais(salon.id).catch(() => null);
        for (const m of d?.membres ?? []) if (m.userId.endsWith(`:${domaine}`)) connus.add(m.userId);
      }
      const admins = new Set(await adminsServeur().catch(() => [] as string[]));
      for (const a of admins) connus.add(a);
      const robot = (id: string) => ["@conduit", "@conduwuit", "@continuwuity", "@server", "@admin"].includes(id.split(":")[0].toLowerCase());
      const entries = [...connus].filter((id) => !robot(id)).map((userId) => ({ userId, isAdmin: admins.has(userId) }));
      entries.sort((a, b) => (a.isAdmin === b.isAdmin ? a.userId.localeCompare(b.userId) : a.isAdmin ? -1 : 1));
      setPermUsers(entries);
    } catch (err) {
      console.error("[Sion] Failed to load permissions:", err);
    } finally {
      setPermLoading(false);
    }
    return;
  }, []);

  useEffect(() => {
    if (showPermissions) loadPermUsers();
  }, [showPermissions, loadPermUsers]);

  const handleToggleAdmin = async (userId: string, makeAdmin: boolean) => {
    setPermAction(userId);
    try {
      const adminRoomId = findAdminRoom();

      // Build the list of rooms to apply the change to. We restrict to rooms
      // where WE (the current admin) are joined AND have power level 100,
      // because the Matrix API requires that to read/write state events.
      // The Continuwuity admin API can list rooms we aren't in, but those
      // requests return 404/403, so filter them out upfront.
      const targetRoomIds: string[] = [];
      // Joined rooms, except direct messages and the administration room, where
      // the user is an administrator (creator of a v12 room: infinite level).
      for (const salon of cacheRust.salonsConnus()) {
        if (salon.id === adminRoomId || salon.isDM) continue;
        const d = await cacheRust.detailsFrais(salon.id).catch(() => null);
        if ((d?.moi ?? 0) >= 100) targetRoomIds.push(salon.id);
      }

      if (makeAdmin) {
        // Promouvoir : flag homeserver + join admin room + set PL 100 partout
        await sendAdminCommand(`!admin users make-user-admin ${userId}`);
        if (adminRoomId) {
          try {
            await forcerEntree(userId, adminRoomId);
          } catch { /* may already be in the room */ }
        }
        // Continuwuity has no `force-promote` bot command, so we set PL via
        // the Matrix API. targetRoomIds is already pre-filtered to rooms
        // where we have admin powers, so M_FORBIDDEN errors should be rare.
        for (const roomId of targetRoomIds) {
          const d = await cacheRust.detailsFrais(roomId).catch(() => null);
          if (!d?.membres.some((m) => m.userId === userId)) {
            try {
              await forcerEntree(userId, roomId);
            } catch { /* ignore — already member or cannot join */ }
          }
          try {
            await matrixService.setUserPowerLevel(roomId, userId, 100);
          } catch (err) {
            console.warn(`[Sion] Could not set PL 100 for ${userId} in ${roomId}:`, err);
          }
        }
      } else {
        // Demote: force-demote in all the non-DM rooms + leave the admin room
        for (const roomId of targetRoomIds) {
          try {
            await sendAdminCommand(`!admin users force-demote ${userId} ${roomId}`);
          } catch { /* ignore */ }
        }

        // Force-leave admin room
        if (adminRoomId) {
          try {
            await sendAdminCommand(`!admin users force-leave-room ${userId} ${adminRoomId}`);
          } catch { /* ignore */ }
        }
      }

      setPermUsers((prev) =>
        prev.map((u) => u.userId === userId ? { ...u, isAdmin: makeAdmin } : u)
      );
    } catch (err) {
      console.error("[Sion] Failed to toggle admin:", err);
    } finally {
      setPermAction(null);
    }
  };

  const handleCreateChannel = async () => {
    if (!newChannelName.trim() || creating) return;
    setCreating(true);
    try {
      await matrixService.createChannel(newChannelName.trim(), newChannelIsVoice, newChannelIsPublic, newChannelEncrypted);
      setShowCreateModal(false);
      setNewChannelName("");
      setNewChannelIsVoice(false);
      setNewChannelIsPublic(true);
      setNewChannelEncrypted(false);
    } catch (err) {
      console.error("[Sion] Failed to create channel:", err);
    } finally {
      setCreating(false);
    }
  };

  const actions = [
    { label: t("admin.actions.createRoom"), icon: <PlusIcon />, onClick: () => setShowCreateModal(true), enabled: true },
    { label: t("admin.actions.manageRooms"), icon: <ServerIcon />, onClick: () => setShowRoomManager(true), enabled: true },
    { label: t("admin.actions.permissions"), icon: <ShieldIcon />, onClick: () => setShowPermissions(true), enabled: true },
  ];

  return (
    <div style={{
      background: 'var(--color-surface-container)',
      borderRadius: 16,
      padding: '10px 12px',
    }}>
      <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
        {actions.map((action, i) => (
          <button
            key={i}
            disabled={!action.enabled}
            onClick={action.enabled ? action.onClick : undefined}
            title={action.label}
            style={{
              display: 'flex',
              alignItems: 'center',
              justifyContent: 'flex-start',
              gap: 10,
              width: '100%',
              minHeight: 40,
              padding: '10px 12px',
              borderRadius: 12,
              border: 'none',
              background: 'var(--color-surface-container-high)',
              cursor: action.enabled ? 'pointer' : 'default',
              color: 'var(--color-on-surface-variant)',
              opacity: action.enabled ? 1 : 0.4,
              fontSize: 12,
              textAlign: 'left',
              fontFamily: 'inherit',
              transition: 'background 200ms',
            }}
            onMouseEnter={(e) => { if (action.enabled) e.currentTarget.style.background = 'var(--color-primary-container)'; }}
            onMouseLeave={(e) => { e.currentTarget.style.background = 'var(--color-surface-container-high)'; }}
          >
            <span style={{ display: 'flex', flexShrink: 0 }} aria-hidden="true">{action.icon}</span>{action.label}
          </button>
        ))}
      </div>

      {showRoomManager && <GestionSalonsServeur onFermer={() => setShowRoomManager(false)} />}

      {showCreateModal && (
        <Modale titre={t("channels.createTitle")} onFermer={() => setShowCreateModal(false)}>
          <ChampModale
            value={newChannelName}
            onChange={(e) => setNewChannelName(e.target.value)}
            placeholder={t("channels.channelName")}
            autoFocus
            onKeyDown={(e) => { if (e.key === "Enter") handleCreateChannel(); }}
          />
          <div style={{ display: 'flex', gap: 8, marginBottom: 20 }}>
            <ChoixModale actif={!newChannelIsVoice} onClick={() => setNewChannelIsVoice(false)}>{t("common.text")}</ChoixModale>
            <ChoixModale actif={newChannelIsVoice} onClick={() => setNewChannelIsVoice(true)}>{t("common.voice")}</ChoixModale>
          </div>
          <div style={{ display: 'flex', gap: 8, marginBottom: 20 }}>
            <ChoixModale actif={newChannelIsPublic} onClick={() => setNewChannelIsPublic(true)}>{t("channels.accessPublic")}</ChoixModale>
            <ChoixModale actif={!newChannelIsPublic} onClick={() => setNewChannelIsPublic(false)}>{t("channels.accessInvite")}</ChoixModale>
          </div>
          <div style={{ display: 'flex', gap: 8, marginBottom: newChannelEncrypted ? 8 : 20 }}>
            <ChoixModale actif={!newChannelEncrypted} onClick={() => setNewChannelEncrypted(false)}>{t("admin.actions.unencrypted")}</ChoixModale>
            <ChoixModale actif={newChannelEncrypted} onClick={() => setNewChannelEncrypted(true)}>🔒 {t("admin.actions.encrypted")}</ChoixModale>
          </div>
          {newChannelEncrypted && (
            <div style={{
              marginBottom: 20,
              padding: '8px 12px',
              borderRadius: 12,
              background: 'var(--color-surface-container-high)',
              fontSize: 11,
              color: 'var(--color-on-surface-variant)',
              lineHeight: 1.4,
            }}>
              ⚠️ {t("admin.actions.encryptionHint")}
            </div>
          )}
          <ActionsModale>
            <BoutonModale onClick={() => { setShowCreateModal(false); setNewChannelName(""); }}>
              {t("common.cancel")}
            </BoutonModale>
            <BoutonModale ton="principal" onClick={handleCreateChannel} disabled={!newChannelName.trim() || creating}>
              {creating ? t("channels.creating") : t("common.create")}
            </BoutonModale>
          </ActionsModale>
        </Modale>
      )}

      {showPermissions && (
        <Modale titre={t("admin.actions.permissions")} onFermer={() => setShowPermissions(false)} largeur={500} hauteurMax="70vh">
          {permLoading ? (
            <div style={{ padding: 20, textAlign: 'center', color: 'var(--color-outline)', fontSize: 13 }}>
              ...
            </div>
          ) : (
            <div style={{ overflow: 'auto', flex: 1, display: 'flex', flexDirection: 'column', gap: 4 }}>
              {permUsers.map((user) => {
                const name = user.userId.match(/^@([^:]+):/)?.[1] || user.userId;
                return (
                  <div
                    key={user.userId}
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
                      <div style={{
                        fontSize: 13,
                        fontWeight: 500,
                        color: 'var(--color-on-surface)',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                        display: 'flex',
                        alignItems: 'center',
                        gap: 6,
                      }}>
                        {name}
                        {user.isAdmin && (
                          <span style={{
                            fontSize: 9,
                            fontWeight: 700,
                            padding: '1px 6px',
                            borderRadius: 8,
                            background: 'var(--color-primary)',
                            color: 'var(--color-on-primary)',
                            textTransform: 'uppercase',
                            letterSpacing: '0.05em',
                          }}>
                            admin
                          </span>
                        )}
                      </div>
                      <div style={{ fontSize: 11, color: 'var(--color-outline)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                        {user.userId}
                      </div>
                    </div>
                    <button
                      onClick={() => handleToggleAdmin(user.userId, !user.isAdmin)}
                      disabled={permAction === user.userId}
                      style={{
                        padding: '6px 14px',
                        borderRadius: 16,
                        border: 'none',
                        cursor: permAction === user.userId ? 'not-allowed' : 'pointer',
                        fontSize: 12,
                        fontWeight: 500,
                        fontFamily: 'inherit',
                        flexShrink: 0,
                        marginLeft: 8,
                        background: user.isAdmin
                          ? 'var(--color-error-container)'
                          : 'var(--color-primary-container)',
                        color: user.isAdmin
                          ? 'var(--color-error)'
                          : 'var(--color-on-primary-container)',
                        opacity: permAction === user.userId ? 0.5 : 1,
                      }}
                    >
                      {user.isAdmin
                        ? t("admin.actions.removeAdmin")
                        : t("admin.actions.makeAdmin")}
                    </button>
                  </div>
                );
              })}
              {permUsers.length === 0 && (
                <div style={{ padding: 20, textAlign: 'center', color: 'var(--color-outline)', fontSize: 13 }}>
                  {t("admin.activeUsers.none")}
                </div>
              )}
            </div>
          )}
          <ActionsModale style={{ marginTop: 16 }}>
            <BoutonModale onClick={() => setShowPermissions(false)}>
              {t("common.cancel")}
            </BoutonModale>
          </ActionsModale>
        </Modale>
      )}
    </div>
  );
}
