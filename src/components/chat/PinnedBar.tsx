import { useState, useEffect, useRef, type CSSProperties } from "react";
import { useTranslation } from "react-i18next";
import { PinIcon } from "../icons";
import { useAppStore } from "../../stores/useAppStore";
import { useLayoutStore } from "../../stores/useLayoutStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import * as matrixService from "../../services/matrixService";
import { plainPreview } from "../../utils/plainPreview";
import { allerAuMessage } from "../../services/allerAuMessage";

const FLECHE: CSSProperties = {
  width: 24,
  height: 24,
  borderRadius: 6,
  border: 'none',
  background: 'transparent',
  color: 'var(--color-on-surface-variant)',
  cursor: 'pointer',
  fontSize: 14,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  padding: 0,
};

export function PinnedBar() {
  const { t } = useTranslation();
  const activeChannel = useAppStore((s) => s.activeChannel);
  const messages = useMatrixStore((s) => s.messages);
  // Subscribe to pinnedVersion to re-render when pins change
  useMatrixStore((s) => s.pinnedVersion);

  const pinnedIds = activeChannel ? matrixService.getPinnedEventIds(activeChannel) : [];
  const channelMessages = messages[activeChannel] || [];

  // Match pinned IDs to actual messages
  // Newest first, like the complete list. The raw order of the Matrix state
  // event is that of the successive additions, so oldest first: the banner and
  // the list would show the same pins in opposite orders.
  const pinnedMessages = (pinnedIds
    .map((id) => channelMessages.find((m) => m.eventId === id || m.id === id))
    .filter(Boolean) as typeof channelMessages)
    .slice()
    .sort((a, b) => (b.ts ?? 0) - (a.ts ?? 0));

  const [activeIndex, setActiveIndex] = useState(0);
  const isPaused = useRef(false);

  // Reset index when channel or pinned messages change
  useEffect(() => {
    setActiveIndex(0);
  }, [activeChannel, pinnedMessages.length]);

  // Automatic rotation every 5 s when several pinned messages are loaded. The
  // timer lives in the effect rather than in a memoised `useCallback`: manual
  // memoisation brought nothing and kept the React compiler from handling the
  // component.
  const pinnedCount = pinnedMessages.length;
  useEffect(() => {
    if (pinnedCount <= 1) return;
    const minuteur = setInterval(() => {
      if (!isPaused.current) setActiveIndex((i) => (i + 1) % pinnedCount);
    }, 5000);
    return () => clearInterval(minuteur);
  }, [pinnedCount]);

  // Based on the IDs, not on the loaded messages: an old pinned message is not
  // in the local thread, and hiding the bar for that reason would make these
  // pins impossible to reach.
  if (pinnedIds.length === 0) return null;

  const currentPinned = pinnedMessages.length > 0
    ? pinnedMessages[activeIndex % pinnedMessages.length]
    : null;

  const handleClick = () => {
    // No pinned message loaded in the rotation: open the panel, which fetches
    // them from the server.
    if (!currentPinned) { useLayoutStore.getState().ouvrirPanneau("pinned"); return; }
    const eventId = currentPinned.eventId || String(currentPinned.id);
    allerAuMessage(eventId);
  };

  const handlePrev = (e: React.MouseEvent) => {
    e.stopPropagation();
    isPaused.current = true;
    setActiveIndex((i) => (i - 1 + pinnedMessages.length) % pinnedMessages.length);
    // Resume auto-scroll after 10s of no manual interaction
    setTimeout(() => { isPaused.current = false; }, 10000);
  };

  const handleNext = (e: React.MouseEvent) => {
    e.stopPropagation();
    isPaused.current = true;
    setActiveIndex((i) => (i + 1) % pinnedMessages.length);
    setTimeout(() => { isPaused.current = false; }, 10000);
  };

  return (
    <div
      onClick={handleClick}
      style={{
        // Anchor of the list panel: without `relative`, its `top: 100%` would
        // refer to the container of the whole chat column and place it under
        // the visible area.
        position: 'relative',
        display: 'flex',
        alignItems: 'center',
        gap: 10,
        padding: '8px 24px',
        background: 'var(--color-surface-container)',
        borderBottom: '1px solid var(--color-outline-variant)',
        cursor: 'pointer',
        transition: 'background 150ms',
        minHeight: 40,
      }}
      onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--color-surface-container-high)'; }}
      onMouseLeave={(e) => { e.currentTarget.style.background = 'var(--color-surface-container)'; }}
    >
      <PinIcon />

      {/* Progress dots for multiple pins */}
      {pinnedMessages.length > 1 && (
        <div style={{
          display: 'flex',
          flexDirection: 'column',
          gap: 3,
          marginRight: 4,
          flexShrink: 0,
        }}>
          {pinnedMessages.map((_, i) => (
            <div
              key={i}
              style={{
                width: 3,
                height: i === activeIndex ? 10 : 6,
                borderRadius: 2,
                background: i === activeIndex ? 'var(--color-primary)' : 'var(--color-outline-variant)',
                transition: 'all 200ms',
              }}
            />
          ))}
        </div>
      )}

      <div style={{
        flex: 1,
        minWidth: 0,
        display: 'flex',
        flexDirection: 'column',
        gap: 1,
      }}>
        <span style={{
          fontSize: 11,
          fontWeight: 600,
          color: 'var(--color-primary)',
        }}>
          {currentPinned ? currentPinned.user : t("chat.pinnedList")}
        </span>
        <span style={{
          fontSize: 12,
          color: 'var(--color-on-surface-variant)',
          overflow: 'hidden',
          textOverflow: 'ellipsis',
          whiteSpace: 'nowrap',
        }}>
          {currentPinned
            ? (plainPreview(currentPinned.text)
               // A message without text is an attachment: its name says more
               // than a generic label, and the complete list already shows it.
               || currentPinned.attachments?.[0]?.name
               || (currentPinned.attachments?.length
                   ? t("chat.attachedFile")
                   : "..."))
            : t("chat.pinnedCount", { count: pinnedIds.length })}
        </span>
      </div>

      {/* Complete list: the rotation only shows the loaded pinned messages. */}
      <button
        type="button"
        // Opens the PANEL of the pinned messages instead of an anchored bubble,
        // which the video of a share could cover. A panel can be moved.
        onClick={(e) => { e.stopPropagation(); useLayoutStore.getState().basculerPanneau("pinned"); }}
        title={t("chat.pinnedList")}
        style={{
          width: 24, height: 24, borderRadius: 6, border: 'none', flexShrink: 0,
          background: 'transparent',
          color: 'var(--color-on-surface-variant)', cursor: 'pointer',
          display: 'flex', alignItems: 'center', justifyContent: 'center', padding: 0,
        }}
        onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--color-secondary-container)'; }}
        onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
      >
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round">
          <line x1="8" y1="6" x2="21" y2="6" /><line x1="8" y1="12" x2="21" y2="12" />
          <line x1="8" y1="18" x2="21" y2="18" /><line x1="3" y1="6" x2="3.01" y2="6" />
          <line x1="3" y1="12" x2="3.01" y2="12" /><line x1="3" y1="18" x2="3.01" y2="18" />
        </svg>
      </button>

      {/* Nav arrows for multiple pins */}
      {pinnedMessages.length > 1 && (
        <div style={{ display: 'flex', gap: 4, flexShrink: 0 }}>
          <button
            onClick={handlePrev}
            style={FLECHE}
            onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--color-secondary-container)'; }}
            onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
          >
            ▲
          </button>
          <button
            onClick={handleNext}
            style={FLECHE}
            onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--color-secondary-container)'; }}
            onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
          >
            ▼
          </button>
        </div>
      )}

      {pinnedMessages.length > 1 && (
        <span style={{
          fontSize: 10,
          color: 'var(--color-outline)',
          flexShrink: 0,
        }}>
          {activeIndex + 1}/{pinnedMessages.length}
        </span>
      )}
    </div>
  );
}
