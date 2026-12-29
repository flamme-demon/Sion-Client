import { useState, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { useAdminStore } from "../../stores/useAdminStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { sendAdminCommand } from "../../services/adminCommandService";
import * as cacheRust from "../../services/cacheRust";
import { ActionsModale, BoutonModale, Modale } from "../Modale";

interface StatItem {
  label: string;
  value: string;
  color?: string;
  onClick?: () => void;
}

interface StatSection {
  titleKey: string;
  items: StatItem[];
}

function val(v: string | number | null, isLoading: boolean): string {
  if (isLoading) return "...";
  if (v === null) return "N/A";
  return String(v);
}

export function AdminStats() {
  const { t } = useTranslation();
  const { data, isLoading } = useAdminStore();
  const channels = useMatrixStore((s) => s.channels);
  const [userModal, setUserModal] = useState<{ title: string; users: { name: string; userId: string }[] } | null>(null);

  const voiceCount = channels.filter((c) => c.hasVoice).length;
  const textCount = channels.filter((c) => !c.hasVoice).length;

  const showRegisteredUsers = () => {
    void (async () => {
      const domaine = (useMatrixStore.getState().currentUserId ?? "").split(":")[1] ?? "";
      const vus = new Map<string, string>();
      for (const salon of cacheRust.salonsConnus()) {
        const d = await cacheRust.detailsFrais(salon.id).catch(() => null);
        for (const m of d?.membres ?? []) {
          if (m.userId.endsWith(`:${domaine}`) && !m.userId.includes("conduit")) vus.set(m.userId, m.displayName);
        }
      }
      const users = [...vus].map(([userId, name]) => ({ userId, name })).sort((a, b) => a.name.localeCompare(b.name));
      setUserModal({ title: t("admin.users.registered"), users });
    })();
    return;
  };

  // Uptime + RAM serveur via admin commands
  const [uptime, setUptime] = useState("...");
  const [ram, setRam] = useState("...");
  const initRef = useRef(false);
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

  useEffect(() => {
    if (initRef.current) return;
    initRef.current = true;

    const fetchServerInfo = async () => {
      try {
        const uptimeResp = await sendAdminCommand("!admin server uptime");
        setUptime(uptimeResp.replace(/<[^>]+>/g, "").trim());
      } catch {
        setUptime("N/A");
      }

      try {
        const memResp = await sendAdminCommand("!admin server memory-usage");
        const clean = memResp.replace(/<[^>]+>/g, " ");
        const match = clean.match(/Memory buffers:\s*([\d.]+\s*\w+)/i);
        setRam(match ? match[1] : "N/A");
      } catch {
        setRam("N/A");
      }
    };

    fetchServerInfo();
    intervalRef.current = setInterval(fetchServerInfo, 60000);

    return () => {
      if (intervalRef.current) clearInterval(intervalRef.current);
    };
  }, []);

  const sections: StatSection[] = [
    {
      titleKey: "admin.users.title",
      items: [
        { label: t("admin.users.registered"), value: val(data.totalUsers, isLoading), onClick: showRegisteredUsers },
      ],
    },
    {
      titleKey: "admin.rooms.title",
      items: [
        { label: t("admin.rooms.voice"), value: String(voiceCount) },
        { label: t("admin.rooms.text"), value: String(textCount) },
        { label: t("admin.rooms.total"), value: val(data.totalRooms, isLoading) },
      ],
    },
    {
      titleKey: "boards.server",
      items: [
        { label: t("admin.server.version"), value: val(data.serverName && data.serverVersion ? `${data.serverName} ${data.serverVersion}` : (data.serverVersion ?? null), isLoading) },
        { label: t("admin.server.uptime"), value: uptime },
        { label: t("admin.server.ram"), value: ram },
      ],
    },
  ];

  return (
    <>
      {sections.map((section) => (
        <div key={section.titleKey} style={{
          background: 'var(--color-surface-container)',
          borderRadius: 16,
          padding: '14px 16px',
        }}>
          <div style={{
            fontSize: 11,
            fontWeight: 600,
            textTransform: 'uppercase' as const,
            letterSpacing: '0.06em',
            color: 'var(--color-on-surface-variant)',
            marginBottom: 10,
          }}>
            {t(section.titleKey)}
          </div>
          {section.items.map((item, i) => (
            <div
              key={i}
              onClick={item.onClick}
              style={{
                display: 'flex',
                justifyContent: 'space-between',
                alignItems: 'center',
                padding: '5px 4px',
                fontSize: 12,
                borderRadius: 8,
                cursor: item.onClick ? 'pointer' : 'default',
                transition: 'background 150ms',
              }}
              onMouseEnter={(e) => { if (item.onClick) e.currentTarget.style.background = 'var(--color-surface-container-high)'; }}
              onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
            >
              <span style={{ color: 'var(--color-on-surface-variant)' }}>{item.label}</span>
              <span style={{ fontWeight: 600, fontVariantNumeric: 'tabular-nums', color: item.color || 'var(--color-on-surface)' }}>
                {item.value}
              </span>
            </div>
          ))}
        </div>
      ))}

      {userModal && (
        <Modale titre={<>{userModal.title} ({userModal.users.length})</>} onFermer={() => setUserModal(null)} largeur={400} hauteurMax="60vh">
          <div style={{ overflow: 'auto', flex: 1, display: 'flex', flexDirection: 'column', gap: 2 }}>
            {userModal.users.length === 0 ? (
              <div style={{ padding: 20, textAlign: 'center', color: 'var(--color-outline)', fontSize: 13 }}>
                {t("admin.activeUsers.none")}
              </div>
            ) : userModal.users.map((user) => (
              <div
                key={user.userId}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  padding: '8px 12px',
                  borderRadius: 12,
                  background: 'var(--color-surface-container-high)',
                }}
              >
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ fontSize: 13, fontWeight: 500, color: 'var(--color-on-surface)' }}>
                    {user.name}
                  </div>
                  <div style={{ fontSize: 10, color: 'var(--color-outline)' }}>
                    {user.userId}
                  </div>
                </div>
              </div>
            ))}
          </div>
          <ActionsModale style={{ marginTop: 16 }}>
            <BoutonModale onClick={() => setUserModal(null)}>
              {t("common.cancel")}
            </BoutonModale>
          </ActionsModale>
        </Modale>
      )}
    </>
  );
}
