import { useEffect, useRef, useMemo, useCallback, useState } from "react";
import type { CSSProperties } from "react";
import { useTranslation } from "react-i18next";
import { Message, GalerieImagesProvider } from "./Message";
import { LecteursMessage } from "./LecteursMessage";
import { useAppStore, APP_SESSION_START_TS } from "../../stores/useAppStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import { findAdminRoom } from "../../services/adminCommandService";
import { PRESENCE_EVENTS, etatPresence } from "../../services/premierPlan";
import { useIsMobile } from "../../hooks/useIsMobile";
import { groupesImages, lignesMosaique, ratioImage } from "../../utils/mosaique";
import "./Mosaique.css";
import { SelectionMessagesContext } from "./selectionMessages";
import { BarreSelectionMessages } from "./BarreSelectionMessages";
import { MarkdownRenderer } from "./MarkdownRenderer";
import { useFenetreMessages } from "../../hooks/useFenetreMessages";

const EMPTY_MESSAGES: never[] = [];
const SCROLL_TOP_THRESHOLD = 100;
/** Limit of the paginations to reach an old pinned message. */
const MAX_JUMP_PAGES = 25;
/**
 * Most pages loaded to find the last read message when a room opens (~30
 * messages each; the Rust core only keeps 300 anyway).
 */
const MAX_PAGES_DERNIER_LU = 12;
/**
 * Below this, an open room loads its history by itself (one page of the Rust
 * core, like `HISTORY_FILL` of the GPUI client).
 */
const HISTORIQUE_MINIMUM = 30;

/** Returns true if both timestamps fall on the same calendar day (local time). */
function isSameDay(a: number, b: number): boolean {
  const da = new Date(a);
  const db = new Date(b);
  return (
    da.getFullYear() === db.getFullYear() &&
    da.getMonth() === db.getMonth() &&
    da.getDate() === db.getDate()
  );
}

/** Format a date for the day separator chip: "Aujourd'hui" / "Hier" / "8 avril" / "8 avril 2025". */
function formatDaySeparator(ts: number): string {
  const d = new Date(ts);
  const now = new Date();
  if (isSameDay(ts, now.getTime())) return "Aujourd'hui";
  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  if (isSameDay(ts, yesterday.getTime())) return "Hier";
  const sameYear = d.getFullYear() === now.getFullYear();
  return d.toLocaleDateString("fr-FR", {
    day: "numeric",
    month: "long",
    ...(sameYear ? {} : { year: "numeric" }),
  });
}

function DaySeparator({ ts }: { ts: number }) {
  return (
    <div
      style={{
        display: "flex",
        justifyContent: "center",
        margin: "12px 0 8px",
        pointerEvents: "none",
      }}
    >
      <span
        style={{
          padding: "4px 12px",
          borderRadius: 999,
          background: "var(--color-surface-container-high)",
          color: "var(--color-on-surface-variant)",
          fontSize: 11,
          fontWeight: 600,
          letterSpacing: "0.02em",
          textTransform: "capitalize",
          boxShadow: "0 1px 3px rgba(0,0,0,0.15)",
        }}
      >
        {formatDaySeparator(ts)}
      </span>
    </div>
  );
}

function UnreadSeparator({ count }: { count: number }) {
  const { t } = useTranslation();
  return (
    <div style={{
      display: "flex",
      alignItems: "center",
      gap: 8,
      margin: "8px 0",
      pointerEvents: "none",
    }}>
      <div style={{ flex: 1, height: 1, background: "var(--color-error)" }} />
      <span style={{
        fontSize: 10,
        fontWeight: 700,
        color: "var(--color-error)",
        textTransform: "uppercase",
        letterSpacing: "0.05em",
        whiteSpace: "nowrap",
      }}>
        {t("chat.newMessages", { count })}
      </span>
      <div style={{ flex: 1, height: 1, background: "var(--color-error)" }} />
    </div>
  );
}

export function MessageList() {
  const { t } = useTranslation();
  const activeChannel = useAppStore((s) => s.activeChannel);
  const isMobile = useIsMobile();
  const chatVisible = useAppStore((s) => s.mobileView === "chat");
  const messagesMap = useMatrixStore((s) => s.messages);
  const roomHasMore = useMatrixStore((s) => s.roomHasMore);
  const roomLoadingHistory = useMatrixStore((s) => s.roomLoadingHistory);
  const loadRoomHistory = useMatrixStore((s) => s.loadRoomHistory);
  const lastReadMessageId = useAppStore((s) => s.lastReadMessageId);
  const setLastReadMessageId = useAppStore((s) => s.setLastReadMessageId);

  const messages = useMemo(() => messagesMap[activeChannel] || EMPTY_MESSAGES, [messagesMap, activeChannel]);
  const isLoading = activeChannel ? roomLoadingHistory[activeChannel] ?? false : false;
  const hasMore = activeChannel ? roomHasMore[activeChannel] ?? false : false;

  const scrollToMessageId = useAppStore((s) => s.scrollToMessageId);
  const setScrollToMessageId = useAppStore((s) => s.setScrollToMessageId);
  const [highlightedId, setHighlightedId] = useState<string | null>(null);
  const [pendingJump, setPendingJump] = useState<string | null>(null);

  const containerRef = useRef<HTMLDivElement>(null);
  const lireConteneur = useCallback(() => containerRef.current, []);
  const contentRef = useRef<HTMLDivElement>(null);
  const isAtBottomRef = useRef(true);
  // Start as null so the first render after mount (including a reload with
  // an already-restored activeChannel) is treated as a channel switch and
  // triggers the initial scroll positioning. Otherwise the user lands at
  // the scroll container's default (top) on reload.
  const prevChannelRef = useRef<string | null>(null);
  const prevMessagesLenRef = useRef(0);
  /**
   * Last message of the list at the previous render: THIS is what tells an
   * addition at the bottom (new message) from one at the TOP (history loaded
   * while going up). Both make the array grow, but only the first justifies
   * sticking to the bottom.
   */
  const prevLastIdRef = useRef<string | null>(null);
  const suppressScrollLoadRef = useRef(false);
  /** Height and position just before an upward pagination. */
  const prependAnchorRef = useRef<{ height: number; top: number } | null>(null);
  const channelJustChangedRef = useRef(false);
  /**
   * True once the view is placed when the room opens: before that, reaching the
   * bottom (scrolling adjusted by a change of content) does not count as
   * reading, or messages never shown would be marked read.
   */
  const positionneRef = useRef(false);
  /**
   * Until when the "new messages" banner is kept in view (timestamp in ms); 0 =
   * no anchoring any more.
   */
  const ancreJusquaRef = useRef(0);
  /**
   * When opening, the last read message was not loaded: the history is loaded
   * up to it to place the unread banner.
   */
  const chercheDernierLuRef = useRef(false);
  const pagesDernierLuRef = useRef(0);

  // Track unread state (disabled for admin room)
  const isAdminRoom = activeChannel === findAdminRoom();
  const [showScrollDown, setShowScrollDown] = useState(false);

  const currentUserId = useMatrixStore((s) => s.currentUserId);

  // --- Presence: a message is only read if someone is there to see it ---
  //
  // With Sion open on a room, at the bottom of the thread, while the user is
  // away, each message would otherwise be marked read at once, and nothing
  // would show what was missed. The presence is that of `premierPlan` (shared
  // with the notifications): window left, hidden, or a minute without any input
  // = away.
  const presentRef = useRef(!isMobile || chatVisible);
  const [present, setPresent] = useState(!isMobile || chatVisible);
  /**
   * Generation of the pending scrolls to the bottom (rAF, timer): a placement
   * on the banner increments it, which cancels them.
   */
  const defilementGenRef = useRef(0);
  const scrollFramesRef = useRef(new Set<number>());
  const scrollTimersRef = useRef(new Set<ReturnType<typeof setTimeout>>());
  const nextScrollFrame = useCallback((work: () => void) => {
    const id = requestAnimationFrame(() => {
      scrollFramesRef.current.delete(id);
      work();
    });
    scrollFramesRef.current.add(id);
  }, []);
  const deferScroll = useCallback((work: () => void, delay: number) => {
    const id = setTimeout(() => {
      scrollTimersRef.current.delete(id);
      work();
    }, delay);
    scrollTimersRef.current.add(id);
  }, []);
  const cancelScrollJobs = useCallback(() => {
    const frames = scrollFramesRef.current;
    const timers = scrollTimersRef.current;
    defilementGenRef.current++;
    prevChannelRef.current = null;
    for (const id of frames) cancelAnimationFrame(id);
    for (const id of timers) clearTimeout(id);
    frames.clear();
    timers.clear();
  }, []);
  // Pending positioning belongs to this room and account, including nested jobs.
  useEffect(() => cancelScrollJobs, [activeChannel, currentUserId, cancelScrollJobs]);

  // Snapshot of lastReadId taken when the channel becomes active.
  // The real lastReadId is bumped to the latest message as soon as markAsRead()
  // fires, which would otherwise make the unread separator vanish instantly.
  // We freeze the anchor here so the separator stays visible while the user
  // reads the channel, and clear it once the user has clearly caught up —
  // either by sending a message themselves, or by idling at the bottom.
  const [sepAnchor, setSepAnchor] = useState<string | undefined>(undefined);
  useEffect(() => {
    if (activeChannel && !isAdminRoom) {
      const dernierLu = lastReadMessageId[activeChannel];
      const liste = messagesMap[activeChannel] ?? [];
      const rang = dernierLu ? liste.findIndex((m) => (m.eventId || String(m.id)) === dernierLu) : -1;
      void import("@tauri-apps/plugin-log")
        .then(({ info }) => info(
          `[Sion][non-lus] ouverture salon=${activeChannel} dernier lu=${dernierLu ?? "rien"} (rang ${rang} sur ${liste.length} chargés)`,
        ))
        .catch(() => {});
      setSepAnchor(lastReadMessageId[activeChannel]);
    } else {
      setSepAnchor(undefined);
    }
    // Intentionally NOT depending on lastReadMessageId — we only refresh
    // the anchor on channel switch, not on markAsRead updates.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [activeChannel, isAdminRoom]);

  // Dismiss the separator once the user has engaged with the channel —
  // sending a message is the strongest signal that they've caught up.
  // We detect it by watching the last message: if it's from us and arrived
  // after the channel became active, clear the anchor.
  const channelOpenedAtRef = useRef<number>(0);
  useEffect(() => {
    channelOpenedAtRef.current = Date.now();
  }, [activeChannel]);
  // Away, the user's own message proves nothing: it left from the notification
  // (or another device) without this room being seen.
  useEffect(() => {
    if (!sepAnchor || messages.length === 0 || !currentUserId || !presentRef.current) return;
    const last = messages[messages.length - 1];
    if (last.senderId === currentUserId && (last.ts ?? 0) >= channelOpenedAtRef.current) {
      setSepAnchor(undefined);
    }
  }, [messages, sepAnchor, currentUserId]);

  // Find the index of the unread separator (skip our own messages)
  const { unreadSepIndex, unreadCount } = useMemo(() => {
    if (!sepAnchor || messages.length === 0) return { unreadSepIndex: -1, unreadCount: 0 };
    const idx = messages.findIndex((m) => (m.eventId || String(m.id)) === sepAnchor);
    if (idx === -1 || idx >= messages.length - 1) return { unreadSepIndex: -1, unreadCount: 0 };
    // Count only messages from others after the last read
    let othersCount = 0;
    for (let i = idx + 1; i < messages.length; i++) {
      if (messages[i].senderId !== currentUserId) othersCount++;
    }
    if (othersCount === 0) return { unreadSepIndex: -1, unreadCount: 0 };
    // Place separator before the first unread message from someone else
    let sepIdx = idx + 1;
    while (sepIdx < messages.length && messages[sepIdx].senderId === currentUserId) sepIdx++;
    return { unreadSepIndex: sepIdx, unreadCount: othersCount };
  }, [sepAnchor, messages, currentUserId]);

  // Mark messages as read when at bottom
  const markAsRead = useCallback((raison: string = "?") => {
    // Nobody in front of the screen: nothing is read (see "Presence").
    if (!presentRef.current || (isMobile && !chatVisible)) return;
    if (!activeChannel || messages.length === 0) return;
    let dernier = messages.length - 1;
    while (dernier >= 0 && messages[dernier].sending) dernier--;
    if (dernier < 0) return;
    const lastMsg = messages[dernier];
    const lastId = lastMsg.eventId || String(lastMsg.id);
    if (lastId && lastId !== lastReadMessageId[activeChannel]) {
      setLastReadMessageId(activeChannel, lastId);
      // Diagnostics: who marks as read, and from where (was the view at the
      // bottom?)
      const el = containerRef.current;
      const ecart = el ? Math.round(el.scrollHeight - el.scrollTop - el.clientHeight) : -1;
      void import("@tauri-apps/plugin-log")
        .then(({ info }) => info(
          `[Sion][non-lus] lu (${raison}) salon=${activeChannel} jusqu'à ${lastId} ; avant ${lastReadMessageId[activeChannel] ?? "rien"} ; vue à ${ecart} px du bas`,
        ))
        .catch(() => {});
    }
  }, [activeChannel, messages, lastReadMessageId, setLastReadMessageId, isMobile, chatVisible]);

  /** Values of the last render, for the listeners of the window. */
  const courantRef = useRef<{ salon: string | null; dernierLu: string | undefined; lire: () => void }>({
    salon: null, dernierLu: undefined, lire: () => {},
  });
  useEffect(() => {
    courantRef.current = {
      salon: activeChannel && !isAdminRoom ? activeChannel : null,
      dernierLu: activeChannel ? lastReadMessageId[activeChannel] : undefined,
      lire: () => markAsRead("retour de présence"),
    };
  });
  useEffect(() => {
    // Evaluated again at each event of the window; `premierPlan`, loaded at
    // startup, has already updated its state (its listeners were set before
    // these).
    const evaluer = () => {
      const etat = etatPresence();
      // The chat stays mounted behind the rooms: the hidden messages are not
      // read until the user comes back to it.
      const p = etat.present && (!isMobile || chatVisible);
      if (p === presentRef.current) return;
      presentRef.current = p;
      setPresent(p);
      void import("@tauri-apps/plugin-log")
        .then(({ info }) => info(
          `[Sion][présence] ${p ? "présent" : "absent"} (visible=${etat.visible}, fenêtre quittée=${etat.quittee})`,
        ))
        .catch(() => {});
      const { salon, dernierLu, lire } = courantRef.current;
      if (!p) {
        // Leaving: what arrives from now on is new, the banner will be placed
        // just before it (without overwriting a banner already shown).
        if (salon) setSepAnchor((a) => a ?? dernierLu);
      } else if (isAtBottomRef.current) {
        // Back, at the bottom of the thread: everything is in sight. The banner
        // stays.
        lire();
      }
    };
    for (const e of PRESENCE_EVENTS) window.addEventListener(e, evaluer, { passive: true });
    document.addEventListener("visibilitychange", evaluer);
    const premier = window.setTimeout(evaluer, 0);
    return () => {
      for (const e of PRESENCE_EVENTS) window.removeEventListener(e, evaluer);
      document.removeEventListener("visibilitychange", evaluer);
      window.clearTimeout(premier);
    };
  }, [isMobile, chatVisible]);

  // Scroll to bottom helper
  const scrollToBottom = useCallback(() => {
    // A placement on the unread banner in the meantime cancels this scroll (see
    // `placerSurSeparateur`).
    const generation = ++defilementGenRef.current;
    const doScroll = () => {
      if (generation !== defilementGenRef.current) return;
      const el = containerRef.current;
      if (el) {
        suppressScrollLoadRef.current = true;
        el.scrollTop = el.scrollHeight;
        suppressScrollLoadRef.current = false;
      }
    };
    nextScrollFrame(() => nextScrollFrame(doScroll));
    deferScroll(doScroll, 50);
  }, [nextScrollFrame, deferScroll]);

  // Scroll to unread separator
  const scrollToUnread = useCallback(() => {
    const el = containerRef.current;
    if (!el) return;
    const sep = el.querySelector("[data-unread-sep]");
    if (sep) {
      sep.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }, []);

  // Has the initial scroll for the current channel-open been performed?
  // We only want to fire the positioning scroll once per channel switch
  // (either to the unread separator or to the bottom), even though the
  // messages-change effect may run several times as sync trickles in.
  const initialScrollDoneRef = useRef(false);

  // Compute whether the active channel has unread messages from someone
  // other than the current user. Reads raw state so it works before the
  // sepAnchor memoization catches up with a channel switch.
  const computeHasUnread = useCallback((): boolean => {
    if (!activeChannel || isAdminRoom) return false;
    if (messages.length === 0) return false;
    const currLastReadId = lastReadMessageId[activeChannel];
    // If we don't know the last-read position, or it's outside the loaded
    // window, consider "unread" only messages that arrived this session —
    // matches the badge-count behavior in ChannelItem/ChannelList.
    if (!currLastReadId) {
      return messages.some((m) => (m.ts ?? 0) > APP_SESSION_START_TS && m.senderId !== currentUserId);
    }
    const idx = messages.findIndex((m) => (m.eventId || String(m.id)) === currLastReadId);
    if (idx === -1) {
      return messages.some((m) => (m.ts ?? 0) > APP_SESSION_START_TS && m.senderId !== currentUserId);
    }
    if (idx >= messages.length - 1) return false;
    for (let i = idx + 1; i < messages.length; i++) {
      if (messages[i].senderId !== currentUserId) return true;
    }
    return false;
  }, [activeChannel, isAdminRoom, lastReadMessageId, messages, currentUserId]);

  /**
   * Places the "new messages" banner at the BOTTOM of the view: it is seen on
   * arrival, the new messages are below, out of view, and one has to scroll
   * down to read them, which is what marks them read. At the top of the view, a
   * few new messages could not get up there (the thread stops at its last
   * message). False when it is not in the thread.
   */
  const placerSurSeparateur = useCallback((): boolean => {
    const el = containerRef.current;
    const sep = el?.querySelector<HTMLElement>("[data-unread-sep]");
    if (!el || !sep) return false;
    // Cancels the scrolls to the bottom still pending: scheduled by the change
    // of height of the thread when the room opened, they would run AFTER this
    // placement, bring the view back to the bottom, and mark the unread
    // messages read without having been seen.
    defilementGenRef.current++;
    const basDuBandeau = sep.getBoundingClientRect().bottom - el.getBoundingClientRect().top + el.scrollTop;
    el.scrollTop = Math.max(0, basDuBandeau - el.clientHeight + 8);
    return true;
  }, []);

  /**
   * End of the placement at opening: the "at the bottom" state is read again
   * (when everything fits on the screen, no scroll event would do it) and the
   * reading recorded if it applies.
   */
  const finirPositionnement = useCallback(() => {
    const el = containerRef.current;
    if (!el) return;
    positionneRef.current = true;
    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 50;
    isAtBottomRef.current = atBottom;
    setShowScrollDown(!atBottom);
    if (atBottom) markAsRead("placement à l'ouverture");
  }, [markAsRead]);

  /** One more page of history, view anchored, to find the last read message. */
  const remonterPourDernierLu = useCallback(() => {
    if (!activeChannel) return;
    const el = containerRef.current;
    pagesDernierLuRef.current += 1;
    if (el) prependAnchorRef.current = { height: el.scrollHeight, top: el.scrollTop };
    suppressScrollLoadRef.current = true;
    loadRoomHistory(activeChannel);
  }, [activeChannel, loadRoomHistory]);

  // Position the scroll on channel-open: at the unread separator if the
  // user has a backlog of unread, otherwise at the bottom.
  const positionInitialScroll = useCallback(() => {
    // The banner decides: if it is in the thread, go to it, at the bottom of
    // the view, the new messages below (see `placerSurSeparateur`).
    if (placerSurSeparateur()) {
      // The scrolling is not anchored: a link preview or a picture that takes
      // its size above would push the banner out of view. It is placed again
      // for a few seconds, as long as the user touches nothing (see
      // `arreterAncre` and the height observer).
      ancreJusquaRef.current = Date.now() + 4000;
      nextScrollFrame(finirPositionnement);
      return;
    }
    // The last read message is not loaded (after a restart, the core only loads
    // the recent ones) although others have written: everything loaded is newer
    // than it, so unread. Go up to it (effect "search for the last read"),
    // without marking anything read in the meantime.
    const dernierLu = activeChannel ? lastReadMessageId[activeChannel] : undefined;
    const charge = (id: string) => messages.some((m) => (m.eventId || String(m.id)) === id);
    if (dernierLu && !charge(dernierLu) && hasMore && messages.some((m) => m.senderId !== currentUserId)) {
      chercheDernierLuRef.current = true;
      pagesDernierLuRef.current = 0;
      scrollToBottom();
      remonterPourDernierLu();
      return;
    }
    // Nothing new: at the bottom.
    scrollToBottom();
    nextScrollFrame(finirPositionnement);
  }, [placerSurSeparateur, finirPositionnement, activeChannel, lastReadMessageId, messages, hasMore, currentUserId, scrollToBottom, remonterPourDernierLu, nextScrollFrame]);

  // Search for the last read message (see `positionInitialScroll`): at each
  // loaded page, has the banner appeared?
  useEffect(() => {
    if (!chercheDernierLuRef.current) return;
    if (placerSurSeparateur()) {
      chercheDernierLuRef.current = false;
      ancreJusquaRef.current = Date.now() + 4000;
      nextScrollFrame(finirPositionnement);
      return;
    }
    const dernierLu = activeChannel ? lastReadMessageId[activeChannel] : undefined;
    const trouve = !!dernierLu && messages.some((m) => (m.eventId || String(m.id)) === dernierLu);
    if (isLoading && !trouve) return;
    if (trouve || !hasMore || pagesDernierLuRef.current >= MAX_PAGES_DERNIER_LU) {
      // Found without an unread message from someone else after it, or out of
      // reach: at the bottom.
      chercheDernierLuRef.current = false;
      scrollToBottom();
      nextScrollFrame(finirPositionnement);
      return;
    }
    remonterPourDernierLu();
  }, [messages, isLoading, hasMore, activeChannel, lastReadMessageId, placerSurSeparateur, finirPositionnement, scrollToBottom, remonterPourDernierLu, nextScrollFrame]);

  // On channel change: reset per-channel state and schedule initial scroll.
  // We do NOT call markAsRead unconditionally here — if the channel has
  // unread messages, the user needs to actually scroll through them (or
  // reach the bottom) to clear the badge. This matches Discord's model.
  useEffect(() => {
    if (activeChannel !== prevChannelRef.current) {
      prevChannelRef.current = activeChannel;
      prevMessagesLenRef.current = messages.length;
      channelJustChangedRef.current = true;
      initialScrollDoneRef.current = false;
      positionneRef.current = false;
      ancreJusquaRef.current = 0;
      chercheDernierLuRef.current = false;
    }
  }, [activeChannel, currentUserId, messages.length]);

  // End of the "room just opened" window, 5 s after the change of room, and
  // only that. In the effect above, which also depends on the number of
  // messages, a message arriving during these 5 s would cancel the timer
  // without setting another: the window would never close, and no received
  // message would be marked read any more.
  useEffect(() => {
    const timer = setTimeout(() => { channelJustChangedRef.current = false; }, 5000);
    return () => clearTimeout(timer);
  }, [activeChannel]);

  // When messages change: preserve scroll or auto-scroll
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;

    const prevLen = prevMessagesLenRef.current;
    const currLen = messages.length;
    prevMessagesLenRef.current = currLen;
    // Addition at the TOP (paginated history): the last message does not
    // change. In that case NEVER stick to the bottom (both cases make the array
    // grow).
    const lastId = currLen > 0 ? String(messages[currLen - 1].id ?? "") : null;
    const prevLastId = prevLastIdRef.current;
    prevLastIdRef.current = lastId;
    const isPrepend = prevLen > 0 && currLen > prevLen && !!lastId && lastId === prevLastId;

    // Own-message fast-path: always scroll to bottom when the user just
    // sent something, even if we're still in the channel-just-changed
    // window. Must run BEFORE the channelJustChanged early-return below,
    // otherwise sending a message within 5s of opening the channel leaves
    // the scroll wherever it was.
    // Except when away: a reply sent from the notification takes the path of
    // the other messages (view stopped at the banner, nothing read).
    if (currLen > prevLen && currentUserId && presentRef.current) {
      const lastMsg = messages[currLen - 1];
      if (lastMsg.senderId === currentUserId && (lastMsg.ts ?? 0) >= channelOpenedAtRef.current) {
        scrollToBottom();
        markAsRead("mon message");
        isAtBottomRef.current = true;
        setShowScrollDown(false);
        return;
      }
    }

    if (channelJustChangedRef.current) {
      // First time we have messages (or the array changed) after a channel
      // switch — place the scroll. Guard against multiple triggers so we
      // don't fight the user if they scroll during the 5s window.
      if (!initialScrollDoneRef.current && currLen > 0) {
        initialScrollDoneRef.current = true;
        // Double rAF + short delay: let the sepAnchor state update and the
        // separator render before we try to scroll to it.
        nextScrollFrame(() => {
          nextScrollFrame(() => {
            deferScroll(positionInitialScroll, 30);
          });
        });
      } else if (currLen === 0) {
        // No messages yet; just stay at bottom-ready state.
        scrollToBottom();
      }
      return;
    }

    if (currLen <= prevLen) return;

    // (Own-message fast-path handled above, before channelJustChanged early-return.)

    if ((!isAtBottomRef.current || isPrepend) && prevLen > 0) {
      suppressScrollLoadRef.current = true;
      const ancre = prependAnchorRef.current;
      // The view is put back on the content it showed: everything added above
      // increased the total height by as much, and `scrollTop` did not move.
      const restaurer = () => {
        if (!ancre) return;
        const delta = el.scrollHeight - ancre.height;
        if (delta > 0) el.scrollTop = ancre.top + delta;
      };
      restaurer();
      // The media take their final height afterwards (decoded picture, video
      // metadata). Adjust as long as the height moves, briefly, instead of
      // freezing a correction on a premature measure.
      const observer = new ResizeObserver(restaurer);
      for (const enfant of Array.from(el.children).slice(0, 40)) {
        observer.observe(enfant);
      }
      window.setTimeout(() => {
        observer.disconnect();
        prependAnchorRef.current = null;
        suppressScrollLoadRef.current = false;
      }, 1200);
      return;
    }

    // Never stick to the bottom for an addition at the TOP (paginated history).
    if (isAtBottomRef.current && !isPrepend) {
      // Away: the view no longer follows the bottom of the thread, it stops on
      // the banner; on return, one scrolls down to read what arrived.
      if (!presentRef.current && placerSurSeparateur()) return;
      scrollToBottom();
      markAsRead("nouveau message, vue en bas");
    }
  }, [messages, currentUserId, positionInitialScroll, scrollToBottom, markAsRead, placerSurSeparateur, nextScrollFrame, deferScroll]);

  // ResizeObserver — observe the inner CONTENT wrapper, not the scroll viewport.
  // The viewport's box size is fixed, so observing it never fires when a child
  // grows (e.g. a reaction chip added to the last message, an edit making it
  // taller, an image finishing load). Observing the content wrapper catches
  // those height changes; when pinned to the bottom we re-stick. Still one
  // observer total, not 150+ per-child.
  useEffect(() => {
    const contentEl = contentRef.current;
    if (!contentEl) return;
    let lastHeight = contentEl.offsetHeight;
    const ro = new ResizeObserver(() => {
      const currHeight = contentEl.offsetHeight;
      if (currHeight !== lastHeight) {
        lastHeight = currHeight;
        // The unread banner stays in view while the content takes its
        // dimensions (see `positionInitialScroll`).
        if (ancreJusquaRef.current > Date.now() && placerSurSeparateur()) return;
        if (isAtBottomRef.current) scrollToBottom();
      }
    });
    ro.observe(contentEl);
    return () => ro.disconnect();
  }, [scrollToBottom, placerSurSeparateur]);

  const userHasScrolledRef = useRef(false);
  useEffect(() => { userHasScrolledRef.current = false; }, [activeChannel]);

  // A thread received at sign-in may be empty while announcing aPlus. This flag
  // describes the pagination, not a history already loaded. A thread that is
  // too short is completed too: a private conversation whose synchronisation
  // only brought the last message does not scroll, and loading on scroll would
  // never start.
  const historiqueInitialRef = useRef({ salon: "", utilisateur: currentUserId, demandeA: null as number | null });
  useEffect(() => {
    if (historiqueInitialRef.current.salon !== activeChannel || historiqueInitialRef.current.utilisateur !== currentUserId) {
      historiqueInitialRef.current = { salon: activeChannel, utilisateur: currentUserId, demandeA: null };
    }
    if (!activeChannel) return;
    const historique = roomHasMore[activeChannel];
    if (historique === false || (historique === true && messages.length >= HISTORIQUE_MINIMUM) || roomLoadingHistory[activeChannel]) return;
    // One page at a time, and the next only if the previous one added messages:
    // an empty page or a failed request stops the filling. Coming back to the
    // room allows a new attempt.
    const precedente = historiqueInitialRef.current.demandeA;
    if (precedente !== null && messages.length <= precedente) return;
    historiqueInitialRef.current.demandeA = messages.length;
    void import("@tauri-apps/plugin-log").then(({ info }) => info(
      `[Sion][historique] chargement initial salon=${activeChannel} messages=${messages.length}`,
    )).catch(() => {});
    void loadRoomHistory(activeChannel);
  }, [activeChannel, currentUserId, messages.length, roomHasMore, roomLoadingHistory, loadRoomHistory]);

  // Stick to the bottom again when the AVAILABLE HEIGHT changes.
  //
  // The initial placement is done with the height of the moment. The screen
  // share view is mounted later, being loaded lazily, and takes its place above
  // the list: the bottom moves, `scrollTop` does not, and the view ends up
  // several messages too high. Same effect when resizing the window or opening
  // a panel of the dock.
  //
  // Only when the view was already at the bottom: someone reading the history
  // must not be brought back by force. And never during an upward pagination,
  // which handles its own position.
  useEffect(() => {
    const el = containerRef.current;
    if (!el) return;
    let hauteurPrecedente = el.clientHeight;
    const observer = new ResizeObserver(() => {
      const courant = containerRef.current;
      if (!courant) return;
      if (courant.clientHeight === hauteurPrecedente) return;
      hauteurPrecedente = courant.clientHeight;
      if (prependAnchorRef.current || suppressScrollLoadRef.current) return;
      if (!isAtBottomRef.current) return;
      courant.scrollTop = courant.scrollHeight;
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  /** The user takes over: the unread banner is no longer kept in view. */
  const arreterAncre = useCallback(() => { ancreJusquaRef.current = 0; }, []);

  /**
   * Unread messages from others remain below: red dot on the "go to the bottom"
   * arrow.
   */
  const nonLusEnDessous = useMemo(() => computeHasUnread(), [computeHasUnread]);

  // The banner disappears 5 s after EVERYTHING was read (bottom reached, user
  // present), not before: it marks where the new messages started. Watching the
  // arrow go from visible to hidden was not enough: any return of the arrow
  // within these 5 s cancelled the timer without starting it again.
  useEffect(() => {
    if (!sepAnchor || !present || nonLusEnDessous) return;
    const minuteur = setTimeout(() => setSepAnchor(undefined), 5000);
    return () => clearTimeout(minuteur);
  }, [sepAnchor, present, nonLusEnDessous]);

  // Scroll handler
  const cibleIndex = messages.findIndex(m => (m.eventId || String(m.id)) === (pendingJump ?? scrollToMessageId));
  const cibleAffichage = cibleIndex >= 0 ? cibleIndex : unreadSepIndex;
  const { debut: debutAffiche, afficherPlus } = useFenetreMessages(activeChannel, messages, cibleAffichage, lireConteneur);
  const handleScroll = useCallback(() => {
    const el = containerRef.current;
    if (!el) return;

    const atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 50;
    const wasAtBottom = isAtBottomRef.current;
    isAtBottomRef.current = atBottom;

    // Only update state when it actually changes (avoids re-rendering 158 messages)
    if (wasAtBottom !== atBottom) {
      setShowScrollDown(!atBottom);
      // Not before the view was placed at the opening of the room: an
      // adjustment of the scrolling is not a reading.
      if (atBottom && positionneRef.current) markAsRead("défilement jusqu'en bas");
    }

    if (!atBottom) {
      channelJustChangedRef.current = false;
      userHasScrolledRef.current = true;
    }

    if (suppressScrollLoadRef.current || channelJustChangedRef.current) return;
    if (!userHasScrolledRef.current) return;
    const isScrollable = el.scrollHeight > el.clientHeight + 10;
    if (isScrollable && el.scrollTop < SCROLL_TOP_THRESHOLD && debutAffiche > 0) {
      afficherPlus();
      return;
    }
    if (isScrollable && el.scrollTop < SCROLL_TOP_THRESHOLD && activeChannel && hasMore && !isLoading) {
      // Snapshot BEFORE the pagination: the only measure that survives
      // everything inserted at the top. Adding the height of the first children
      // of the DOM would assume that they match the added messages one for one,
      // which is wrong with the loading indicator, a date separator, or a media
      // whose height arrives later.
      prependAnchorRef.current = { height: el.scrollHeight, top: el.scrollTop };
      loadRoomHistory(activeChannel);
    }
  }, [activeChannel, hasMore, isLoading, loadRoomHistory, markAsRead, debutAffiche, afficherPlus]);

  // Go to a given message (pinned bar).
  //
  // A pinned message may be several months old: it is then not in the loaded
  // part of the thread.
  //
  // The history is therefore loaded until the target is found, page after page
  // and with a limit: without it, a pinned message that was deleted or is out
  // of reach would load the whole room.
  const jumpPagesRef = useRef(0);
  useEffect(() => {
    if (!scrollToMessageId) return;
    jumpPagesRef.current = 0;
    setPendingJump(scrollToMessageId);
    setScrollToMessageId(null);
  }, [scrollToMessageId, setScrollToMessageId]);

  useEffect(() => {
    if (!pendingJump) return;
    const el = containerRef.current;
    if (!el) return;
    const cible = el.querySelector(`[data-event-id="${pendingJump}"]`);
    if (cible) {
      // No animated scroll: the target may have just arrived in the middle of
      // an insertion at the top, and an animation would start from a position
      // that no longer exists when it ends.
      suppressScrollLoadRef.current = true;
      cible.scrollIntoView({ block: "center" });
      setHighlightedId(pendingJump);
      setTimeout(() => setHighlightedId(null), 2000);
      setPendingJump(null);
      window.setTimeout(() => { suppressScrollLoadRef.current = false; }, 600);
      return;
    }
    if (!activeChannel || !hasMore || jumpPagesRef.current >= MAX_JUMP_PAGES) {
      // Out of reach: give up without letting the pagination run away, and show
      // the whole message rather than nothing.
      useAppStore.getState().setApercuMessage(pendingJump);
      setPendingJump(null);
      return;
    }
    if (isLoading) return;
    jumpPagesRef.current += 1;
    suppressScrollLoadRef.current = true;
    // Same anchoring as when going up by hand: without it, each page added at
    // the top let a view "stuck to the bottom" go down again, and the list
    // moved up and down without ever showing the target.
    if (el) prependAnchorRef.current = { height: el.scrollHeight, top: el.scrollTop };
    isAtBottomRef.current = false;
    loadRoomHistory(activeChannel);
  }, [pendingJump, messages, activeChannel, hasMore, isLoading, loadRoomHistory, setScrollToMessageId]);

  const groupes = useMemo(() => groupesImages(messages, unreadSepIndex), [messages, unreadSepIndex]);
  const groupesAffiches = groupes.filter(g => g.debut + g.messages.length > debutAffiche);
  const [choix, setChoix] = useState({ salon: activeChannel, utilisateur: currentUserId, ids: new Set<string>() });
  useEffect(() => {
    const vider = () => setChoix({ salon: useAppStore.getState().activeChannel, utilisateur: useMatrixStore.getState().currentUserId, ids: new Set() });
    const salon = useAppStore.subscribe((s, avant) => { if (s.activeChannel !== avant.activeChannel) vider(); });
    const compte = useMatrixStore.subscribe((s, avant) => { if (s.currentUserId !== avant.currentUserId) vider(); });
    return () => { salon(); compte(); };
  }, []);
  const selection = useMemo(() => choix.salon === activeChannel && choix.utilisateur === currentUserId ? choix.ids : new Set<string>(), [choix, activeChannel, currentUserId]);
  const basculer = useCallback((id: string) => setChoix((c) => {
    const ids = new Set(c.salon === activeChannel && c.utilisateur === currentUserId ? c.ids : []);
    if (ids.has(id)) ids.delete(id); else ids.add(id);
    return { salon: activeChannel, utilisateur: currentUserId, ids };
  }), [activeChannel, currentUserId]);
  const ajouterSelection = useCallback((nouveaux: string[]) => setChoix((c) => ({ salon: activeChannel, utilisateur: currentUserId,
    ids: new Set([...(c.salon === activeChannel && c.utilisateur === currentUserId ? c.ids : []), ...nouveaux]) })), [activeChannel, currentUserId]);
  const contexteSelection = useMemo(() => ({ ids: selection, basculer, ajouter: ajouterSelection }), [selection, basculer, ajouterSelection]);
  const cliquerSelection = (id: string) => (event: React.MouseEvent) => {
    if (!selection.size) return;
    event.preventDefault(); event.stopPropagation(); basculer(id);
  };
  return (
    <SelectionMessagesContext.Provider value={contexteSelection}>
    <div style={{ position: "relative", display: "flex", flexDirection: "column", flex: 1, minWidth: 0, minHeight: 0, overflow: "hidden" }}>
      {selection.size > 0 && <BarreSelectionMessages key={`${activeChannel}:${currentUserId}`} salon={activeChannel} ids={selection}
        onAnnuler={() => setChoix({ salon: activeChannel, utilisateur: currentUserId, ids: new Set() })}
        onRetirer={(ids) => setChoix((c) => ({ ...c, ids: new Set([...c.ids].filter((id) => !ids.includes(id))) }))} />}
      {/* Unread messages banner (top) */}
      {unreadCount > 0 && showScrollDown && (
        <button
          onClick={scrollToUnread}
          style={{
            position: "absolute",
            top: 0,
            left: "50%",
            transform: "translateX(-50%)",
            zIndex: 10,
            padding: "5px 16px",
            borderRadius: "0 0 12px 12px",
            border: "none",
            background: "var(--color-primary)",
            color: "var(--color-on-primary)",
            fontSize: 11,
            fontWeight: 600,
            cursor: "pointer",
            fontFamily: "inherit",
            boxShadow: "0 2px 8px rgba(0,0,0,0.3)",
          }}
        >
          {t("chat.unreadCount", { count: unreadCount })}
        </button>
      )}

      <div
        ref={containerRef}
        onWheel={arreterAncre}
        onTouchStart={arreterAncre}
        onMouseDown={arreterAncre}
        onKeyDown={arreterAncre}
        className="sion-messages flex-1 overflow-y-auto overflow-x-hidden px-6 py-5 flex flex-col min-w-0"
        onScroll={handleScroll}
      >
        <div ref={contentRef} className="flex flex-col min-w-0">
        {/* Top indicator */}
        {isLoading && (
          <div className="text-center text-text-muted text-sm py-3">{t("common.loading")}</div>
        )}
        {!isLoading && !hasMore && debutAffiche === 0 && messages.length > 0 && (
          <div className="text-center text-text-muted text-sm py-3">{t("chat.conversationStart")}</div>
        )}

        {groupesAffiches.map(({ debut: i, messages: groupe }) => {
          const msg = groupe[0];
          const prev = i > 0 ? messages[i - 1] : null;
          const showDaySeparator =
            msg.ts !== undefined && (i === groupesAffiches[0].debut || (prev?.ts !== undefined && !isSameDay(prev.ts, msg.ts)));
          const showHeader = i === groupesAffiches[0].debut || showDaySeparator || (msg.senderId && messages[i - 1].senderId
            ? messages[i - 1].senderId !== msg.senderId : messages[i - 1].user !== msg.user);
          const eventId = msg.eventId || String(msg.id);
          const showUnreadSep = i === unreadSepIndex;
          return (
            <div key={msg.id} data-event-id={groupe.length === 1 ? eventId : undefined} style={{ minWidth: 0 }} onClickCapture={groupe.length === 1 ? cliquerSelection(eventId) : undefined}>
              {showUnreadSep && <div data-unread-sep><UnreadSeparator count={unreadCount} /></div>}
              {showDaySeparator && msg.ts !== undefined && <DaySeparator ts={msg.ts} />}
              {groupe.length > 1 ? <GalerieImagesProvider key={`galerie-${eventId}`} count={groupe.length}><Message
                message={msg}
                showHeader={showHeader}
                isFirst={i === 0}
                highlighted={groupe.length === 1 && highlightedId === eventId}
              >{groupe.length > 1 ? <div className="sion-mosaique" data-images={groupe.length}>
                {lignesMosaique(groupe).map((ligne) => <div key={ligne[0].id} className="sion-mosaique-ligne">{ligne.map((image) => {
                  const id = image.eventId || String(image.id);
                  const ratio = ratioImage(image);
                  return <div key={image.id} data-event-id={id} style={{ flex: `${ratio} 1 0`, "--sion-ratio-image": ratio } as CSSProperties} onClickCapture={cliquerSelection(id)}>
                    <Message message={image} showHeader={false} isFirst={false} enMosaique indexGalerie={groupe.indexOf(image)} groupeIds={groupe.map((m) => m.eventId || String(m.id))} highlighted={highlightedId === id} />
                    {activeChannel && <div className="sion-lecteurs-image"><LecteursMessage salon={activeChannel} eventId={id} /></div>}
                  </div>;
                })}</div>)}
                {(msg.text.trim() || msg.formattedBody) ? <div className="sion-mosaique-legende" onClickCapture={cliquerSelection(eventId)} style={{
                  background: msg.senderId === currentUserId ? 'var(--color-primary-container)' : 'var(--color-surface-container-high)',
                  color: msg.senderId === currentUserId ? 'var(--color-on-primary-container)' : 'var(--color-on-surface)',
                }}>
                  <MarkdownRenderer content={msg.text} formattedBody={msg.formattedBody} msgtype={msg.msgtype} />
                  <span className="sion-mosaique-legende-heure">{groupe.at(-1)?.time}</span>
                </div> : <span className="sion-mosaique-heure">{groupe.at(-1)?.time}</span>}
              </div> : undefined}</Message></GalerieImagesProvider> : <Message
                message={msg}
                showHeader={showHeader}
                isFirst={i === 0}
                highlighted={highlightedId === eventId}
              />}
              {groupe.length === 1 && activeChannel && <LecteursMessage salon={activeChannel} eventId={eventId} />}
            </div>
          );
        })}
        </div>
      </div>

      {/* Scroll to bottom button */}
      {showScrollDown && (
        <button
          onClick={() => {
            // The user has control: the banner is no longer kept in view.
            ancreJusquaRef.current = 0;
            scrollToBottom();
            markAsRead("flèche");
            // Force state update — when the chat fits on screen no scroll
            // event fires after scrollToBottom, so handleScroll never clears
            // showScrollDown and the banner would otherwise stay visible.
            isAtBottomRef.current = true;
            setShowScrollDown(false);
          }}
          style={{
            position: "absolute",
            bottom: 12,
            right: 24,
            zIndex: 10,
            width: 36,
            height: 36,
            borderRadius: "50%",
            border: "none",
            background: "var(--color-surface-container-high)",
            color: "var(--color-on-surface)",
            fontSize: 16,
            cursor: "pointer",
            boxShadow: "0 2px 8px rgba(0,0,0,0.3)",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="3" strokeLinecap="round" strokeLinejoin="round">
            <polyline points="6 9 12 15 18 9" />
          </svg>
          {nonLusEnDessous && (
            <span
              aria-label={t("chat.unreadBelow")}
              style={{
                position: "absolute", top: 0, right: 0, width: 10, height: 10, borderRadius: "50%",
                background: "var(--color-error)", border: "2px solid var(--color-surface-container-high)",
              }}
            />
          )}
        </button>
      )}
    </div>
    </SelectionMessagesContext.Provider>
  );
}
