import { useTranslation } from "react-i18next";
import i18n from "../../i18n";
import { Fragment, useEffect, useState, useRef } from "react";
import { SettingsIcon, ArrowLeftIcon } from "../icons";
import { useSettingsStore, type VoiceCue } from "../../stores/useSettingsStore";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { useIsMobile } from "../../hooks/useIsMobile";
import { useClickOutside } from "../../hooks/useClickOutside";
import { NativeAudioSettings } from "./NativeAudioSettings";
import { useThemeStore } from "../../stores/useThemeStore";
import { BUILTIN_THEMES } from "../../themes/builtin";
import { getActiveTheme, parseThemeFile, previewTheme, themeToJson, resolveThemeTokens } from "../../services/themeService";
import { defautsDeContraste } from "../../themes/contrast";
import { ACCENTS_PROPOSES, tokensAccent } from "../../themes/accent";
import type { Theme } from "../../themes/types";
import { UpdateSettings } from "./UpdateSettings";
import { SUR_ANDROID } from "../../utils/plateforme";
import { purgerCachesApplication } from "../../services/purgeCache";


type SettingsTab = "general" | "audio" | "channel" | "advanced";

export function SettingsPanel() {
  const { t } = useTranslation();
  const isMobile = useIsMobile();
  const toggleSettings = useAppStore((s) => s.toggleSettings);
  const panelRef = useRef<HTMLDivElement>(null);
  // Click-outside-to-close — disabled on mobile (full-screen overlay)
  useClickOutside(panelRef, toggleSettings, !isMobile);
  const [activeTab, setActiveTab] = useState<SettingsTab>("general");
  const [purgingCache, setPurgingCache] = useState(false);
  const [purgeCacheError, setPurgeCacheError] = useState(false);

  // --- Apparence (thèmes) ---
  const themeId = useThemeStore((s) => s.themeId);
  const customThemes = useThemeStore((s) => s.customThemes);
  const setThemeId = useThemeStore((s) => s.setThemeId);
  const upsertCustomTheme = useThemeStore((s) => s.upsertCustomTheme);
  const removeCustomTheme = useThemeStore((s) => s.removeCustomTheme);
  const accent = useThemeStore((s) => s.accent);
  const setAccent = useThemeStore((s) => s.setAccent);
  const themeFileRef = useRef<HTMLInputElement>(null);
  const [themeMsg, setThemeMsg] = useState<{ ok: boolean; text: string; avertissement?: boolean } | null>(null);
  const allThemes = [...BUILTIN_THEMES, ...customThemes];
  // Aperçu au survol d'une vignette, après un court arrêt : balayer la liste
  // ne doit pas faire clignoter toute l'interface d'un thème à l'autre.
  const apercuRef = useRef<number | undefined>(undefined);
  /** Lance un aperçu après l'arrêt, ou rétablit tout de suite le choix
   *  enregistré (`null`). */
  const planifierApercu = (apercu: (() => void) | null) => {
    window.clearTimeout(apercuRef.current);
    if (!apercu) {
      previewTheme(null);
      return;
    }
    apercuRef.current = window.setTimeout(apercu, 150);
  };
  const survolerTheme = (theme: Theme | null) => planifierApercu(theme ? () => previewTheme(theme) : null);
  /** `hex` : une pastille ; `null` : la pastille « du thème ». */
  const survolerAccent = (hex: string | null) => planifierApercu(() => previewTheme(null, hex));
  const themeActif = allThemes.find((th) => th.id === themeId) ?? BUILTIN_THEMES[0];
  const primaireDuTheme = resolveThemeTokens(themeActif)["color-primary"];
  // Réglages fermés pendant un aperçu : le thème choisi revient.
  useEffect(() => () => {
    window.clearTimeout(apercuRef.current);
    previewTheme(null);
  }, []);

  const handleThemeImport = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (themeFileRef.current) themeFileRef.current.value = "";
    if (!file) return;
    try {
      const parsed = parseThemeFile(await file.text());
      if ("error" in parsed) {
        setThemeMsg({ ok: false, text: `${t("settings.themeErrInvalid")} (${parsed.error})` });
        return;
      }
      upsertCustomTheme(parsed.theme);
      // Importé quand même — l'utilisateur reste maître —, mais prévenu
      // qu'une partie du texte se lira mal.
      const defauts = defautsDeContraste(resolveThemeTokens(parsed.theme));
      if (defauts.length > 0) {
        const pire = defauts[0];
        setThemeMsg({
          ok: true,
          avertissement: true,
          text: t("settings.themeImportedLowContrast", {
            name: parsed.theme.name,
            count: defauts.length,
            texte: pire.texte.replace(/^color-/, ""),
            fond: pire.fond.replace(/^color-/, ""),
            rapport: pire.rapport.toLocaleString(i18n.language, { maximumFractionDigits: 1 }),
            minimum: pire.minimum,
          }),
        });
        return;
      }
      setThemeMsg({ ok: true, text: t("settings.themeImported", { name: parsed.theme.name }) });
    } catch {
      setThemeMsg({ ok: false, text: t("settings.themeErrInvalid") });
    }
  };

  const handleThemeExport = () => {
    // WebKitGTK n'expose pas toujours navigator.clipboard : textarea +
    // execCommand, l'implémentation la plus compatible, déclenchée par le clic.
    try {
      const ta = document.createElement("textarea");
      ta.value = themeToJson(getActiveTheme());
      ta.style.position = "fixed";
      ta.style.opacity = "0";
      document.body.appendChild(ta);
      ta.select();
      const ok = document.execCommand("copy");
      ta.remove();
      setThemeMsg({ ok, text: ok ? t("settings.themeCopied") : t("settings.themeCopyFailed") });
    } catch {
      setThemeMsg({ ok: false, text: t("settings.themeCopyFailed") });
    }
  };

  const mutedSpeakAlert = useSettingsStore((s) => s.mutedSpeakAlert);
  const joinMuted = useSettingsStore((s) => s.joinMuted);
  const linkPreviews = useSettingsStore((s) => s.linkPreviews);
  const setMutedSpeakAlert = useSettingsStore((s) => s.setMutedSpeakAlert);
  const setJoinMuted = useSettingsStore((s) => s.setJoinMuted);
  const setLinkPreviews = useSettingsStore((s) => s.setLinkPreviews);
  const defaultChannel = useSettingsStore((s) => s.defaultChannel);
  const autoJoinVoice = useSettingsStore((s) => s.autoJoinVoice);
  const setDefaultChannel = useSettingsStore((s) => s.setDefaultChannel);
  const setAutoJoinVoice = useSettingsStore((s) => s.setAutoJoinVoice);
  const enableGifs = useSettingsStore((s) => s.enableGifs);
  const setEnableGifs = useSettingsStore((s) => s.setEnableGifs);
  const screenShareAudio = useSettingsStore((s) => s.screenShareAudio);
  const setScreenShareAudio = useSettingsStore((s) => s.setScreenShareAudio);
  const voiceChannelSounds = useSettingsStore((s) => s.voiceChannelSounds);
  const setVoiceChannelSounds = useSettingsStore((s) => s.setVoiceChannelSounds);
  const muteSoundsWhenDeafened = useSettingsStore((s) => s.muteSoundsWhenDeafened);
  const partagesVideoReseauMobile = useSettingsStore((s) => s.partagesVideoReseauMobile);
  const setPartagesVideoReseauMobile = useSettingsStore((s) => s.setPartagesVideoReseauMobile);
  const setMuteSoundsWhenDeafened = useSettingsStore((s) => s.setMuteSoundsWhenDeafened);
  // One sound row with its preview. Shared by the gated voice cues
  // (join/leave/timeout) and the always-on event sounds (poke/kick/memberKicked).
  const renderCueRow = ({ cue, label }: { cue: VoiceCue; label: string }) => (
    <div key={cue} style={{ display: 'flex', alignItems: 'center', gap: 8, padding: '8px 0 0', borderTop: '1px solid var(--color-surface-container-highest)', marginTop: 8 }}>
      <div style={{ flex: 1, minWidth: 0 }}>
        <div style={{ fontSize: 13, color: 'var(--color-on-surface)' }}>{label}</div>
        <div style={{ fontSize: 11, color: 'var(--color-on-surface-variant)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
          {t("settings.cueDefault")}
        </div>
      </div>
      <button
        type="button"
        title={t("settings.cuePreview")}
        onClick={async () => {
          const { previewCue } = await import("../../services/voiceChannelSounds");
          previewCue(cue);
        }}
        style={{ padding: '6px 10px', borderRadius: 8, border: 'none', cursor: 'pointer', fontSize: 12, fontFamily: 'inherit', background: 'var(--color-surface-container-high)', color: 'var(--color-on-surface)', flexShrink: 0 }}
      >
        ▶
      </button>
    </div>
  );
  const notificationMode = useSettingsStore((s) => s.notificationMode);
  const language = useSettingsStore((s) => s.language);
  const setLanguage = useSettingsStore((s) => s.setLanguage);
  const setNotificationMode = useSettingsStore((s) => s.setNotificationMode);
  const channels = useMatrixStore((s) => s.channels);

  // Shared styles
  const toggleStyle = (active: boolean): React.CSSProperties => ({
    width: 44, height: 24, borderRadius: 12, border: 'none', cursor: 'pointer',
    position: 'relative', transition: 'background 200ms', flexShrink: 0,
    background: active ? 'var(--color-primary)' : 'var(--color-surface-container-high)',
  });
  const toggleDotStyle = (active: boolean): React.CSSProperties => ({
    position: 'absolute', top: 3, left: active ? 23 : 3, width: 18, height: 18,
    borderRadius: '50%', transition: 'left 200ms',
    background: active ? 'var(--color-on-primary)' : 'var(--color-on-surface-variant)',
  });
  const selectStyle: React.CSSProperties = {
    width: '100%', padding: '8px 12px', borderRadius: 12, border: '2px solid var(--color-outline-variant)',
    background: 'var(--color-surface-container-high)', color: 'var(--color-on-surface)',
    fontSize: 12, fontFamily: 'inherit', outline: 'none',
  };
  const rowStyle: React.CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between' };
  const smallBtnStyle: React.CSSProperties = {
    flex: 1, padding: '8px 10px', borderRadius: 12, border: '1px solid var(--color-outline-variant)',
    background: 'var(--color-surface-container-high)', color: 'var(--color-on-surface)',
    fontSize: 12, fontWeight: 600, fontFamily: 'inherit', cursor: 'pointer',
  };

  // Tab definitions
  const tabs: { id: SettingsTab; label: string; icon: string }[] = [
    { id: "general", label: t("settings.tabGeneral"), icon: "⚙" },
    { id: "audio", label: t("settings.tabAudio"), icon: "🎧" },
    { id: "channel", label: t("settings.tabChannel"), icon: "#" },
    { id: "advanced", label: t("settings.tabAdvanced"), icon: "🔧" },
  ];

  return (
    <div ref={panelRef} style={{
      ...(isMobile ? { position: 'fixed' as const, inset: 0, zIndex: 100, paddingTop: 'env(safe-area-inset-top, 0px)' } : { width: 280, minWidth: 280 }),
      background: 'var(--color-surface-container-low)', display: 'flex', flexDirection: 'column',
    }}>
      {/* Header */}
      <div style={{ display: 'flex', alignItems: 'center', gap: 10, padding: isMobile ? '16px 16px 12px' : '20px 20px 12px' }}>
        {isMobile && (
          <button onClick={toggleSettings} style={{ padding: 8, borderRadius: 12, border: 'none', cursor: 'pointer', background: 'transparent', color: 'var(--color-on-surface)', display: 'flex', alignItems: 'center' }}>
            <ArrowLeftIcon />
          </button>
        )}
        <SettingsIcon />
        <span style={{ fontWeight: 600, fontSize: isMobile ? 16 : 15, color: 'var(--color-on-surface)' }}>{t("settings.title")}</span>
      </div>

      {/* Tab bar */}
      <div style={{ display: 'flex', gap: 2, padding: '0 12px 8px', overflowX: 'auto' }}>
        {tabs.map((tab) => (
          <button
            key={tab.id}
            onClick={() => setActiveTab(tab.id)}
            style={{
              flex: 1, padding: '8px 4px', border: 'none', borderRadius: 12, cursor: 'pointer',
              fontSize: 11, fontWeight: 600, fontFamily: 'inherit', display: 'flex', flexDirection: 'column',
              alignItems: 'center', gap: 2, transition: 'all 150ms',
              background: activeTab === tab.id ? 'var(--color-secondary-container)' : 'transparent',
              color: activeTab === tab.id ? 'var(--color-on-secondary-container)' : 'var(--color-on-surface-variant)',
            }}
          >
            <span style={{ fontSize: 16 }}>{tab.icon}</span>
            {tab.label}
          </button>
        ))}
      </div>

      {/* Tab content */}
      <div style={{ flex: 1, overflowY: 'auto', padding: '0 16px 16px', display: 'flex', flexDirection: 'column', gap: 16 }}>

        {/* === GENERAL === */}
        {activeTab === "general" && (<>
          {/* Apparence — thèmes en fichiers JSON (import/export, cf. §3 de la roadmap) */}
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ fontSize: 14, color: 'var(--color-on-surface)', marginBottom: 10 }}>{t("settings.appearance")}</div>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 6 }}>
              {allThemes.map((th) => {
                const active = th.id === themeId;
                const tokens = resolveThemeTokens(th, accent);
                return (
                  <div key={th.id} style={{ display: 'flex', alignItems: 'center', gap: 6 }}>
                    <button
                      onClick={() => { window.clearTimeout(apercuRef.current); setThemeId(th.id); }}
                      onMouseEnter={() => survolerTheme(active ? null : th)}
                      onMouseLeave={() => survolerTheme(null)}
                      onFocus={() => survolerTheme(active ? null : th)}
                      onBlur={() => survolerTheme(null)}
                      style={{
                        flex: 1, minWidth: 0, display: 'flex', alignItems: 'center', gap: 10,
                        padding: '8px 10px', borderRadius: 12, cursor: 'pointer', fontFamily: 'inherit',
                        border: active ? '2px solid var(--color-primary)' : '1px solid var(--color-outline-variant)',
                        background: active ? 'var(--color-secondary-container)' : 'transparent',
                        textAlign: 'left',
                      }}
                    >
                      <span style={{ display: 'flex', flexShrink: 0 }}>
                        {(["color-surface", "color-surface-container-high", "color-primary"] as const).map((k, i) => (
                          <span
                            key={k}
                            style={{
                              width: 16, height: 16, borderRadius: '50%', flexShrink: 0,
                              marginLeft: i === 0 ? 0 : -5,
                              border: '1px solid var(--color-outline)',
                              background: tokens[k],
                            }}
                          />
                        ))}
                      </span>
                      <span style={{ flex: 1, minWidth: 0 }}>
                        <span style={{ display: 'block', fontSize: 13, fontWeight: 600, color: active ? 'var(--color-on-secondary-container)' : 'var(--color-on-surface)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>
                          {th.name}
                        </span>
                        {th.author && (
                          <span style={{ display: 'block', fontSize: 10, color: active ? 'var(--color-on-secondary-container)' : 'var(--color-outline)' }}>{th.author}</span>
                        )}
                      </span>
                      {active && <span style={{ fontSize: 13, color: 'var(--color-primary)', flexShrink: 0 }}>✓</span>}
                    </button>
                    {th.id.startsWith("custom-") && (
                      <button
                        onClick={() => removeCustomTheme(th.id)}
                        title={t("settings.themeRemove")}
                        style={{ flexShrink: 0, border: 'none', background: 'transparent', color: 'var(--color-on-surface-variant)', cursor: 'pointer', padding: 4, fontSize: 14, lineHeight: 1 }}
                      >×</button>
                    )}
                  </div>
                );
              })}
            </div>
            {/* Couleur d'accent : par-dessus le thème, quel qu'il soit. */}
            <div style={{ fontSize: 13, color: 'var(--color-on-surface)', margin: '14px 0 8px' }}>{t("settings.accent")}</div>
            <div role="radiogroup" aria-label={t("settings.accent")} style={{ display: 'flex', flexWrap: 'wrap', gap: 8, alignItems: 'center' }}>
              {[{ id: "theme", hex: null as string | null }, ...ACCENTS_PROPOSES].map((a, i) => {
                const choisi = a.hex === accent;
                const couleur = a.hex ? tokensAccent(a.hex, themeActif.mode)?.["color-primary"] : primaireDuTheme;
                const nom = t(`settings.accentName.${a.id}`);
                return (
                  <Fragment key={a.id}>
                    <button
                      role="radio"
                      aria-checked={choisi}
                      aria-label={nom}
                      title={nom}
                      onClick={() => { window.clearTimeout(apercuRef.current); setAccent(a.hex); }}
                      onMouseEnter={() => (choisi ? planifierApercu(null) : survolerAccent(a.hex))}
                      onMouseLeave={() => planifierApercu(null)}
                      onFocus={() => (choisi ? planifierApercu(null) : survolerAccent(a.hex))}
                      onBlur={() => planifierApercu(null)}
                      style={{
                        width: 28, height: 28, borderRadius: '50%', padding: 0, cursor: 'pointer',
                        background: couleur,
                        border: choisi ? '2px solid var(--color-on-surface)' : '1px solid var(--color-outline-variant)',
                        boxShadow: choisi ? '0 0 0 2px var(--color-surface-container)' : 'none',
                        display: 'flex', alignItems: 'center', justifyContent: 'center',
                        color: 'var(--color-on-primary)', fontSize: 12, fontWeight: 700,
                      }}
                    >
                      {choisi ? "✓" : ""}
                    </button>
                    {/* Un filet sépare l'accent du thème, le défaut, des pastilles. */}
                    {i === 0 && <span aria-hidden style={{ width: 1, height: 20, background: 'var(--color-outline-variant)' }} />}
                  </Fragment>
                );
              })}
              {/* Couleur libre : le sélecteur du système, sous une pastille
                  arc-en-ciel. Une couleur hors pastilles la montre choisie. */}
              <label
                title={t("settings.accentCustom")}
                style={{
                  position: 'relative', width: 28, height: 28, borderRadius: '50%', cursor: 'pointer',
                  background: 'conic-gradient(hsl(0 75% 60%), hsl(60 75% 55%), hsl(120 60% 50%), hsl(180 65% 50%), hsl(240 70% 65%), hsl(300 65% 60%), hsl(360 75% 60%))',
                  border: accent && !ACCENTS_PROPOSES.some((a) => a.hex === accent)
                    ? '2px solid var(--color-on-surface)'
                    : '1px solid var(--color-outline-variant)',
                }}
              >
                <input
                  type="color"
                  aria-label={t("settings.accentCustom")}
                  value={accent ?? primaireDuTheme}
                  onChange={(e) => setAccent(e.target.value)}
                  style={{ position: 'absolute', inset: 0, opacity: 0, cursor: 'pointer', width: '100%', height: '100%' }}
                />
              </label>
            </div>
            <div style={{ fontSize: 10, color: 'var(--color-outline)', marginTop: 6, lineHeight: 1.45 }}>{t("settings.accentHint")}</div>
            <div style={{ display: 'flex', gap: 8, marginTop: 12 }}>
              <button onClick={() => themeFileRef.current?.click()} style={smallBtnStyle}>{t("settings.themeImport")}</button>
              <button onClick={handleThemeExport} style={smallBtnStyle}>{t("settings.themeExport")}</button>
            </div>
            <div style={{ fontSize: 10, color: 'var(--color-outline)', marginTop: 8, lineHeight: 1.45 }}>{t("settings.themeHint")}</div>
            {themeMsg && (
              <div style={{ fontSize: 11, marginTop: 6, color: themeMsg.avertissement ? 'var(--color-warning)' : themeMsg.ok ? 'var(--color-green)' : 'var(--color-error)' }}>{themeMsg.text}</div>
            )}
            <input ref={themeFileRef} type="file" accept="application/json,.json" onChange={handleThemeImport} style={{ display: 'none' }} />
          </div>
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ marginBottom: 14 }}>
              <div style={{ fontSize: 14, color: 'var(--color-on-surface)', marginBottom: 6 }}>{t("settings.language")}</div>
              <select value={language || i18n.language?.slice(0, 2)} onChange={(e) => setLanguage(e.target.value)} style={selectStyle}>
                <option value="">{t("settings.languageSystem")}</option>
                <option value="fr">{t("settings.languageFr")}</option>
                <option value="en">{t("settings.languageEn")}</option>
              </select>
            </div>

            <div style={{ marginBottom: 14 }}>
              <div style={{ fontSize: 14, color: 'var(--color-on-surface)', marginBottom: 6 }}>{t("settings.defaultChannel")}</div>
              <select value={defaultChannel} onChange={(e) => setDefaultChannel(e.target.value)} style={selectStyle}>
                <option value="">{t("settings.noDefault")}</option>
                {channels.filter((c) => !c.isDM).map((c) => (
                  <option key={c.id} value={c.id}>{c.hasVoice ? `🔊 ${c.name}` : `💬 ${c.name}`}</option>
                ))}
              </select>
            </div>

            {channels.find((c) => c.id === defaultChannel)?.hasVoice && (
              <div style={rowStyle}>
                <div style={{ marginRight: 12 }}>
                  <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.autoJoinVoice")}</div>
                  <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.autoJoinVoiceDesc")}</div>
                </div>
                <button onClick={() => setAutoJoinVoice(!autoJoinVoice)} style={toggleStyle(autoJoinVoice)}>
                  <div style={toggleDotStyle(autoJoinVoice)} />
                </button>
              </div>
            )}
          </div>
        </>)}

        {/* === AUDIO === */}
        {activeTab === "audio" && (<>
          <NativeAudioSettings />
          {/* Microphone */}
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ ...rowStyle, marginBottom: 14 }}>
              <div style={{ marginRight: 12 }}>
                <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.mutedSpeakAlert")}</div>
                <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.mutedSpeakAlertDesc")}</div>
              </div>
              <button onClick={() => setMutedSpeakAlert(!mutedSpeakAlert)} style={toggleStyle(mutedSpeakAlert)}>
                <div style={toggleDotStyle(mutedSpeakAlert)} />
              </button>
            </div>

            <div style={{ ...rowStyle, marginBottom: 14 }}>
              <div style={{ marginRight: 12 }}>
                <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.joinMuted")}</div>
                <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.joinMutedDesc")}</div>
              </div>
              <button onClick={() => setJoinMuted(!joinMuted)} style={toggleStyle(joinMuted)}>
                <div style={toggleDotStyle(joinMuted)} />
              </button>
            </div>

            <div style={rowStyle}>
              <div style={{ marginRight: 12 }}>
                <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.screenShareAudio")}</div>
                <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.screenShareAudioDesc")}</div>
              </div>
              <button onClick={() => setScreenShareAudio(!screenShareAudio)} style={toggleStyle(screenShareAudio)}>
                <div style={toggleDotStyle(screenShareAudio)} />
              </button>
            </div>
          </div>
        </>)}

        {/* === CHAT (notifications + chat options) === */}
        {activeTab === "channel" && (<>
          {/* ---- TEXTE ---- */}
          <div style={{ fontWeight: 700, fontSize: 11, color: 'var(--color-on-surface-variant)', letterSpacing: '0.08em', textTransform: 'uppercase', padding: '0 4px 2px' }}>
            {t("settings.channelTextSection")}
          </div>
          {/* Notification slider */}
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ fontWeight: 600, fontSize: 12, color: 'var(--color-on-surface)', marginBottom: 12, textTransform: 'uppercase', letterSpacing: '0.05em' }}>
              {t("settings.notifications")}
            </div>
            {(() => {
              const modes = ["minimal", "mentions", "all"] as const;
              const idx = modes.indexOf(notificationMode);
              const labels: Record<string, string> = { minimal: t("settings.notifyMinimal"), mentions: t("settings.notifyMentions"), all: t("settings.notifyAll") };
              const titles: Record<string, string> = { minimal: "Minimal", mentions: "Mentions", all: t("settings.notificationAll") };
              return (
                <div>
                  <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', marginBottom: 10 }}>
                    <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.notificationMode")}</div>
                    <span style={{ fontSize: 12, fontWeight: 600, color: 'var(--color-primary)' }}>{titles[notificationMode]}</span>
                  </div>
                  <div style={{ position: 'relative', height: 32, display: 'flex', alignItems: 'center', cursor: 'pointer', padding: '0 6px' }}
                    onClick={(e) => { const rect = e.currentTarget.getBoundingClientRect(); const pct = (e.clientX - rect.left) / rect.width; setNotificationMode(modes[pct < 0.33 ? 0 : pct < 0.66 ? 1 : 2]); }}>
                    <div style={{ position: 'absolute', left: 6, right: 6, height: 4, borderRadius: 2, background: 'var(--color-surface-container-highest)' }} />
                    <div style={{ position: 'absolute', left: 6, width: `${idx * 50}%`, height: 4, borderRadius: 2, background: 'var(--color-primary)', transition: 'width 200ms' }} />
                    {modes.map((_, i) => (
                      <div key={i} style={{
                        position: 'absolute', left: `${i * 50}%`, borderRadius: '50%', transform: 'translateX(-50%)', transition: 'all 200ms', zIndex: 1,
                        width: i === idx ? 20 : 10, height: i === idx ? 20 : 10,
                        background: i <= idx ? 'var(--color-primary)' : 'var(--color-surface-container-highest)',
                        boxShadow: i === idx ? '0 0 0 3px var(--color-surface-container)' : 'none',
                      }} />
                    ))}
                  </div>
                  <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 8, lineHeight: 1.4 }}>{labels[notificationMode]}</div>
                  <div style={{ fontSize: 11, color: 'var(--color-outline)', marginTop: 6 }}>{t("settings.notifyPokeAlways")}</div>
                </div>
              );
            })()}
          </div>

          {/* Chat options */}
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ ...rowStyle, marginBottom: 14 }}>
              <div style={{ marginRight: 12 }}>
                <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.linkPreviews")}</div>
                <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.linkPreviewsDesc")}</div>
              </div>
              <button onClick={() => setLinkPreviews(!linkPreviews)} style={toggleStyle(linkPreviews)}><div style={toggleDotStyle(linkPreviews)} /></button>
            </div>
            <div style={rowStyle}>
              <div style={{ marginRight: 12 }}>
                <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.enableGifs")}</div>
                <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.enableGifsDesc")}</div>
              </div>
              <button onClick={() => setEnableGifs(!enableGifs)} style={toggleStyle(enableGifs)}><div style={toggleDotStyle(enableGifs)} /></button>
            </div>
          </div>

          {/* ---- VOCAL ---- */}
          <div style={{ fontWeight: 700, fontSize: 11, color: 'var(--color-on-surface-variant)', letterSpacing: '0.08em', textTransform: 'uppercase', padding: '8px 4px 2px' }}>
            {t("settings.channelVoiceSection")}
          </div>

          {/* Meeting transcription (local whisper) — model + language. The
              model is fetched on first use; the button just pre-downloads. */}
          {SUR_ANDROID && (
            <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
              <div style={rowStyle}>
                <div style={{ marginRight: 12 }}>
                  <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.partagesReseauMobile")}</div>
                  <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.partagesReseauMobileDesc")}</div>
                </div>
                <button onClick={() => setPartagesVideoReseauMobile(!partagesVideoReseauMobile)} style={toggleStyle(partagesVideoReseauMobile)}>
                  <div style={toggleDotStyle(partagesVideoReseauMobile)} />
                </button>
              </div>
            </div>
          )}
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={voiceChannelSounds ? { ...rowStyle, marginBottom: 8 } : rowStyle}>
              <div style={{ marginRight: 12 }}>
                <div style={{ fontSize: 14, color: 'var(--color-on-surface)' }}>{t("settings.voiceChannelSounds")}</div>
                <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.voiceChannelSoundsDesc")}</div>
              </div>
              <button onClick={() => setVoiceChannelSounds(!voiceChannelSounds)} style={toggleStyle(voiceChannelSounds)}>
                <div style={toggleDotStyle(voiceChannelSounds)} />
              </button>
            </div>

            <div style={{ display: 'flex', alignItems: 'center', padding: '10px 0 0', borderTop: '1px solid var(--color-surface-container-highest)', marginTop: 8 }}>
              <div style={{ flex: 1, marginRight: 12 }}>
                <div style={{ fontSize: 13, color: 'var(--color-on-surface)' }}>{t("settings.muteSoundsWhenDeafened")}</div>
                <div style={{ fontSize: 11, color: 'var(--color-on-surface-variant)', marginTop: 2 }}>{t("settings.muteSoundsWhenDeafenedDesc")}</div>
              </div>
              <button onClick={() => setMuteSoundsWhenDeafened(!muteSoundsWhenDeafened)} style={toggleStyle(muteSoundsWhenDeafened)}>
                <div style={toggleDotStyle(muteSoundsWhenDeafened)} />
              </button>
            </div>

            {voiceChannelSounds && ([
              { cue: "join" as const, label: t("settings.cueJoin") },
              { cue: "leave" as const, label: t("settings.cueLeave") },
              { cue: "timeout" as const, label: t("settings.cueTimeout") },
            ]).map(renderCueRow)}
          </div>

          {/* ---- SONS D'ÉVÉNEMENTS (toujours actifs, personnalisables) ---- */}
          <div style={{ fontWeight: 700, fontSize: 11, color: 'var(--color-on-surface-variant)', letterSpacing: '0.08em', textTransform: 'uppercase', padding: '8px 4px 2px' }}>
            {t("settings.eventSoundsSection")}
          </div>
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)' }}>{t("settings.eventSoundsDesc")}</div>
            {([
              { cue: "poke" as const, label: t("settings.cuePoke") },
              { cue: "kick" as const, label: t("settings.cueKick") },
              { cue: "memberKicked" as const, label: t("settings.cueMemberKicked") },
            ]).map(renderCueRow)}
          </div>

          {/* ---- SONS D'ACTION (mute / sourdine — toujours actifs) ---- */}
          <div style={{ fontWeight: 700, fontSize: 11, color: 'var(--color-on-surface-variant)', letterSpacing: '0.08em', textTransform: 'uppercase', padding: '8px 4px 2px' }}>
            {t("settings.actionSoundsSection")}
          </div>
          <div style={{ background: 'var(--color-surface-container)', borderRadius: 16, padding: 16 }}>
            <div style={{ fontSize: 12, color: 'var(--color-on-surface-variant)' }}>{t("settings.actionSoundsDesc")}</div>
            {([
              { cue: "mute" as const, label: t("settings.cueMute") },
              { cue: "unmute" as const, label: t("settings.cueUnmute") },
              { cue: "deafen" as const, label: t("settings.cueDeafen") },
              { cue: "undeafen" as const, label: t("settings.cueUndeafen") },
            ]).map(renderCueRow)}
          </div>
        </>)}

        {/* === ADVANCED === */}
        {activeTab === "advanced" && (
          <div style={{ padding: '8px 0' }}>
            <UpdateSettings toggleStyle={toggleStyle} toggleDotStyle={toggleDotStyle} />

            <button
              disabled={purgingCache}
              onClick={async () => {
                if (purgingCache || !window.confirm(t("settings.purgeCacheConfirm"))) return;
                setPurgingCache(true);
                setPurgeCacheError(false);
                try {
                  await purgerCachesApplication();
                  window.location.reload();
                } catch {
                  setPurgeCacheError(true);
                } finally {
                  setPurgingCache(false);
                }
              }}
              style={{
                width: '100%', padding: '10px 16px', borderRadius: 20, border: 'none', cursor: 'pointer',
                fontSize: 13, fontWeight: 500, fontFamily: 'inherit',
                background: 'var(--color-error-container)', color: 'var(--color-error)', transition: 'all 200ms',
              }}
            >
              {t(purgingCache ? "settings.purgingCache" : "settings.purgeCache")}
            </button>
            {purgeCacheError && <div role="alert" style={{ marginTop: 8, fontSize: 12, color: 'var(--color-error)' }}>{t("settings.purgeCacheFailed")}</div>}
            <div style={{ marginTop: 24, textAlign: 'center', fontSize: 11, color: 'var(--color-outline)' }}>
              Sion Client v{__APP_VERSION__}
            </div>
          </div>
        )}
      </div>

    </div>
  );
}
