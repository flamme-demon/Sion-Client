import { Bulle } from "./Bulle";
import { useFenetreEtroite } from "../../hooks/useFenetreEtroite";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ServerHeader } from "../sidebar/ServerHeader";
import { ChannelList } from "../sidebar/ChannelList";
import { UserControls } from "../sidebar/UserControls";
import { AccountPopover } from "../sidebar/AccountPopover";
import { VerificationBanner } from "../sidebar/VerificationBanner";
import { useIsMobile } from "../../hooks/useIsMobile";
import { useAppStore } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { MOBILE_VOICE_BAR_HEIGHT } from "../mobile/MobileVoiceBar";
import { ResizeHandle } from "./ResizeHandle";
import {
  useLayoutStore,
  SIDEBAR_RAIL_WIDTH,
  SIDEBAR_MAX_WIDTH,
  SIDEBAR_RAIL_SNAP_OUT,
} from "../../stores/useLayoutStore";

/**
 * Reveal handle of the hidden mode: an 8 px band on the left edge (never
 * clicked by accident), which widens on hover into a small chevron; a click
 * brings the sidebar back as a rail. Ctrl+B cycles through the three modes.
 */
function HiddenSidebarHandle({ onReveal }: { onReveal: () => void }) {
  const { t } = useTranslation();
  const [hover, setHover] = useState(false);
  const label = t("layout.showSidebar");

  return (
    <div
      data-module-salons
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      style={{ position: 'relative', width: 8, flexShrink: 0, height: '100%' }}
    >
      <button
        onClick={onReveal}
        title={label}
        aria-label={label}
        style={{
          position: 'absolute', top: '50%', transform: 'translateY(-50%)',
          left: 0,
          display: 'flex', alignItems: 'center', justifyContent: 'center',
          width: hover ? 20 : 6, height: 64, overflow: 'hidden',
          padding: 0, cursor: 'pointer',
          borderRadius: '0 8px 8px 0',
          border: '1px solid var(--color-outline-variant)',
          borderLeft: 'none',
          background: hover ? 'var(--color-surface-container-high)' : 'var(--color-surface-container)',
          color: 'var(--color-on-surface-variant)',
          transition: 'width 150ms',
        }}
      >
        {hover && (
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
            <polyline points="9 6 15 12 9 18" />
          </svg>
        )}
      </button>
    </div>
  );
}

export function Sidebar() {
  const isMobile = useIsMobile();
  const { t } = useTranslation();
  const connectedVoice = useAppStore((s) => s.connectedVoiceChannel);
  const sidebarMode = useLayoutStore((s) => s.sidebarMode);
  const sidebarWidth = useLayoutStore((s) => s.sidebarWidth);
  const setSidebarWidth = useLayoutStore((s) => s.setSidebarWidth);
  const resetSidebar = useLayoutStore((s) => s.resetSidebar);
  // Small windows only fold the rendering, without changing the saved mode.
  const etroite = useFenetreEtroite();
  // Another device asks for a verification: the emojis to compare only show
  // with the menu unfolded, so unfold it.
  const verificationStep = useMatrixStore((s) => s.verificationStep);
  const needsVerification = useMatrixStore((s) => s.needsVerification);
  useEffect(() => {
    if (needsVerification || verificationStep !== "waiting") return;
    const layout = useLayoutStore.getState();
    if (layout.sidebarMode !== "full") layout.setSidebarMode("full");
  }, [verificationStep, needsVerification]);

  // Mobile: full width, no wide layout.
  if (isMobile) {
    return (
      <div style={{
        width: '100%',
        background: 'var(--color-surface-container-low)',
        display: 'flex',
        flexDirection: 'column',
        height: '100%',
        paddingBottom: connectedVoice ? MOBILE_VOICE_BAR_HEIGHT : 0,
      }}>
        <ServerHeader />
        <VerificationBanner />
        <ChannelList />
        <AccountPopover />
      </div>
    );
  }

  // Hidden: only the reveal handle remains (unfold = click or Ctrl+B).
  if (sidebarMode === "hidden") {
    return <HiddenSidebarHandle onReveal={() => useLayoutStore.getState().setSidebarMode("rail")} />;
  }

  const compact = sidebarMode === "rail" || etroite;
  const width = compact ? SIDEBAR_RAIL_WIDTH : sidebarWidth;
  // Menu on the right: the handle moves to its LEFT edge (the inner one, on the
  // content side) and the drag direction is reversed. Otherwise it stays
  // between the menu and the chat, never on the edge of the window.

  const handle = (
    <ResizeHandle
      side="right"
      value={width}
      // From the rail, the drag starts anchored just under the unfolding
      // threshold: the first pixel to the right unfolds the sidebar.
      startValue={compact ? SIDEBAR_RAIL_SNAP_OUT - 1 : sidebarWidth}
      min={SIDEBAR_RAIL_WIDTH}
      max={SIDEBAR_MAX_WIDTH}
      onChange={setSidebarWidth}
      onReset={resetSidebar}
      label={t("layout.resizeSidebar")}
    />
  );

  return (
    <div data-module-salons style={{ display: 'flex', height: '100%', flexShrink: 0 }}>
      <Bulle as="nav" aria-label={t("layout.channels")} style={{ width, minWidth: width, maxWidth: width, height: '100%' }}>
        <ServerHeader compact={compact} />
        <VerificationBanner compact={compact} />
        <ChannelList compact={compact} />
        <UserControls compact={compact} />
      </Bulle>
      {handle}

    </div>
  );
}
