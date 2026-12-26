import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { onCursorsChange, onCursorClick, broadcastCursor, broadcastCursorHide, broadcastCursorClick, type RemoteCursor, type RemoteCursorClick } from "../../services/cursorService";
import { connectVoiceNativeVideoStream, getVoiceNativeShareAudioState, resolveNativeDisplayName, setVoiceNativeShareAudioMuted, setVoiceNativeShareAudioVolume, onVoiceNativeShareAudio, type VoiceNativeBinaryFrame } from "../../services/voiceNativeService";
import { showVideoMeeting, closeVideoMeeting, selectedMeetingStreams, useMeetingStreams, useVideoMeetingStore } from "../../hooks/useVideoMeeting";
import { useLiveKitStore } from "../../stores/useLiveKitStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLayoutStore, SHARE_VIEW_MIN_VH, SHARE_VIEW_MAX_VH } from "../../stores/useLayoutStore";
import { ResizeHandle } from "../layout/ResizeHandle";
import { useTranslation } from "react-i18next";
import { SpeakerIcon, ScreenIcon, EyeIcon, EyeOffIcon } from "../icons";
import { useIsMobile } from "../../hooks/useIsMobile";
import { useVideoMasqueeStore } from "../../stores/useVideoMasqueeStore";
import { attachTouchSharePointer } from "../../services/touchSharePointer";
import { subscribeVideoFrames } from "../../services/videoFramesService";
import { toggleShareFullscreen } from "../../services/shareFullscreen";

/**
 * Share that can be displayed: the pixels come from the native frame transport,
 * there is no LiveKit track object in the webview any more.
 */
interface ScreenShareInfo {
  participantIdentity: string;
  participantName: string;
  hasAudio: boolean;
}

/**
 * Local audio state per sharer (the Rust engine remembers its own; this is the
 * source of truth of the icons, including for the tabs of the shares that are
 * not active).
 */
const shareAudioState = new Map<string, { muted: boolean; volume: number }>();
function screenShareAudioState(identity: string): { muted: boolean; volume: number } {
  return shareAudioState.get(identity) ?? { muted: false, volume: 1 };
}

/**
 * Letterbox of the share: the black frame around the video (and under the
 * mosaic) is not a surface of the app, media pixels are not themed. Marked
 * `theme-exempt` for the guard against hard-coded colours.
 */
const LETTERBOX_BLACK = "#000"; // theme-exempt: media letterbox

/** Speaker with an X — the muted counterpart to the maison SpeakerIcon,
 *  matched in stroke/size so the toggle doesn't jump. */
function SpeakerMutedIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
      <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
      <line x1="23" y1="9" x2="17" y2="15" />
      <line x1="17" y1="9" x2="23" y2="15" />
    </svg>
  );
}

/** Maximize glyph (four corners): full screen button of the tab bar. */
function ExpandIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <path d="M8 3H5a2 2 0 0 0-2 2v3" />
      <path d="M16 3h3a2 2 0 0 1 2 2v3" />
      <path d="M8 21H5a2 2 0 0 1-2-2v-3" />
      <path d="M16 21h3a2 2 0 0 0 2-2v-3" />
    </svg>
  );
}

function ChevronLeftIcon() {
  return (
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
      <polyline points="15 18 9 12 15 6" />
    </svg>
  );
}

function ChevronRightIcon() {
  return (
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
      <polyline points="9 18 15 12 9 6" />
    </svg>
  );
}

// 60 Hz keeps the native overlay close to the physical pointer. The Rust
// overlay paints each received position directly; there is no extra easing.
const CURSOR_BROADCAST_HZ = 60;
const CURSOR_BROADCAST_INTERVAL = Math.floor(1000 / CURSOR_BROADCAST_HZ);

/**
 * Without a new position during this delay, the viewer hides its cursor (no
 * movement, or window left without a reliable `leave`): the overlay of the
 * sharer and the other viewers do not keep a frozen ghost arrow. A mere move
 * brings it back.
 */
const CURSOR_HIDE_AFTER_MS = 5000;


// Diagnostic counter (cursor stutter): effective re-renders of the overlay,
// logged every 5 s when active.
let cursorRenderCount = 0;
let cursorRenderWindowStart = 0;

/**
 * Cursor layer in direct DOM (outside React): at 30-60 positions/s,
 * re-rendering the whole component stutters; here only `left`/`top` move. SVG
 * arrow + name badge. `textContent` for the name (escaped, as React does).
 */
function syncCursorLayer(
  container: HTMLDivElement | null,
  cache: Map<string, HTMLDivElement>,
  cursors: RemoteCursor[],
  activeIdentity: string | null,
) {
  if (!container) return;
  const visible = new Set<string>();
  for (const c of cursors) {
    if (!c.target || c.target !== activeIdentity) continue;
    visible.add(c.identity);
    let el = cache.get(c.identity);
    if (!el || !el.isConnected) {
      el = document.createElement("div");
      const color = colorForIdentity(c.identity);
      el.dataset.identity = c.identity;
      el.style.cssText =
        "position:absolute;display:flex;flex-direction:column;align-items:flex-start;gap:2px;" +
        "transform:translate(-2px,-2px);transition:left 60ms linear,top 60ms linear;";
      el.innerHTML =
        `<svg width="16" height="22" viewBox="0 0 16 22" style="filter:drop-shadow(0 1px 2px rgba(0,0,0,0.55))">` +
        `<path d="M0 0 L0 16 L4.5 12 L7 18 L9.5 17 L7 11 L12.5 11 Z" fill="${color}" ` +
        `stroke="white" stroke-width="1.2" stroke-linejoin="round"/></svg>`;
      const pill = document.createElement("span");
      pill.style.cssText =
        `background:${color};color:white;font-size:10px;font-weight:600;` +
        `padding:2px 6px;border-radius:4px;white-space:nowrap;` +
        `box-shadow:0 1px 3px rgba(0,0,0,0.35);`;
      el.appendChild(pill);
      container.appendChild(el);
      cache.set(c.identity, el);
    }
    el.style.left = `${c.x * 100}%`;
    el.style.top = `${c.y * 100}%`;
    const pill = el.querySelector("span");
    if (pill && pill.textContent !== c.name) pill.textContent = c.name;
  }
  for (const [id, el] of cache) {
    if (!visible.has(id)) {
      el.remove();
      cache.delete(id);
    }
  }
}

/** Rect of the media *content* (after `object-contain` letterbox/pillarbox)
 *  in viewport coordinates. When the element's aspect doesn't match the
 *  stream's (common when the sharer's screen is ultrawide and we render in
 *  a ~16:9 slot), the rect of the element itself includes black bars; using
 *  it for coordinate math puts the cursor in those bars, and broadcasts
 *  coords that fall outside what the sharer's native overlay can honour.
 *  Derived from the intrinsic dimensions (`videoWidth`/`videoHeight` for
 *  <video>, `width`/`height` for the native canvas), which
 *  carry the stream's intrinsic dimensions. Falls back to the element rect
 *  when metadata hasn't loaded yet. */
function getVideoContentRect(el: HTMLVideoElement | HTMLImageElement | HTMLCanvasElement) {
  const elRect = el.getBoundingClientRect();
  const nativeWidth = el instanceof HTMLCanvasElement ? Number(el.dataset.nativeVideoWidth) : 0;
  const nativeHeight = el instanceof HTMLCanvasElement ? Number(el.dataset.nativeVideoHeight) : 0;
  const vw = el instanceof HTMLVideoElement ? el.videoWidth : el instanceof HTMLImageElement ? el.naturalWidth : nativeWidth || el.width;
  const vh = el instanceof HTMLVideoElement ? el.videoHeight : el instanceof HTMLImageElement ? el.naturalHeight : nativeHeight || el.height;
  if (!vw || !vh || elRect.width === 0 || elRect.height === 0) {
    return { left: elRect.left, top: elRect.top, width: elRect.width, height: elRect.height };
  }
  const elAspect = elRect.width / elRect.height;
  const videoAspect = vw / vh;
  if (videoAspect > elAspect) {
    // Content wider than element → letterbox (bars top+bottom).
    const h = elRect.width / videoAspect;
    return { left: elRect.left, top: elRect.top + (elRect.height - h) / 2, width: elRect.width, height: h };
  }
  // Content taller than element → pillarbox (bars left+right).
  const w = elRect.height * videoAspect;
  return { left: elRect.left + (elRect.width - w) / 2, top: elRect.top, width: w, height: elRect.height };
}

/** Stable per-identity hue so each participant keeps the same cursor color
 *  across sessions. `hashCode` is the common string-to-int trick. */
function colorForIdentity(identity: string): string {
  let h = 0;
  for (let i = 0; i < identity.length; i++) {
    h = ((h << 5) - h + identity.charCodeAt(i)) | 0;
  }
  const hue = Math.abs(h) % 360;
  return `hsl(${hue}, 75%, 55%)`;
}

async function decodeNativeJpeg(bytes: ArrayBuffer): Promise<{ source: CanvasImageSource; close: () => void }> {
  const blob = new Blob([bytes], { type: "image/jpeg" });
  if (typeof createImageBitmap === "function") {
    const bitmap = await createImageBitmap(blob);
    return { source: bitmap, close: () => bitmap.close() };
  }
  // Fallback: decoding through Image + object URL, still without base64.
  const url = URL.createObjectURL(blob);
  const image = new Image();
  try {
    await new Promise<void>((resolve, reject) => {
      image.onload = () => resolve();
      image.onerror = () => reject(new Error("JPEG invalide"));
      image.src = url;
    });
    return { source: image, close: () => URL.revokeObjectURL(url) };
  } catch (err) {
    URL.revokeObjectURL(url);
    throw err;
  }
}

/**
 * Paints a JPEG frame in the canvas of a tile, "contain" (centred black bands):
 * the 2D equivalent of `object-fit: contain`, with the same sharpness trick as
 * the single view (surface at the displayed size).
 */
async function paintFrameToCanvas(canvas: HTMLCanvasElement, frame: VoiceNativeBinaryFrame): Promise<void> {
  canvas.dataset.nativeVideoWidth = String(frame.width);
  canvas.dataset.nativeVideoHeight = String(frame.height);
  const bytes = frame.jpeg.buffer.slice(
    frame.jpeg.byteOffset,
    frame.jpeg.byteOffset + frame.jpeg.byteLength,
  ) as ArrayBuffer;
  const decoded = await decodeNativeJpeg(bytes);
  try {
    const dpr = window.devicePixelRatio || 1;
    const cssW = canvas.clientWidth || 160;
    const cssH = canvas.clientHeight || 90;
    const bw = Math.max(2, Math.round(cssW * dpr));
    const bh = Math.max(2, Math.round(cssH * dpr));
    if (canvas.width !== bw || canvas.height !== bh) {
      canvas.width = bw;
      canvas.height = bh;
    }
    const ctx = canvas.getContext("2d", { alpha: false });
    if (!ctx) return;
    ctx.fillStyle = LETTERBOX_BLACK;
    ctx.fillRect(0, 0, bw, bh);
    const scale = Math.min(bw / frame.width, bh / frame.height);
    const dw = Math.max(1, frame.width * scale);
    const dh = Math.max(1, frame.height * scale);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(decoded.source, (bw - dw) / 2, (bh - dh) / 2, dw, dh);
  } finally {
    decoded.close();
  }
}

/** "2×2 grid" icon: switches the mosaic mode. */
function MosaicIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <rect x="3" y="3" width="8" height="8" rx="1.5" />
      <rect x="13" y="3" width="8" height="8" rx="1.5" />
      <rect x="3" y="13" width="8" height="8" rx="1.5" />
      <rect x="13" y="13" width="8" height="8" rx="1.5" />
    </svg>
  );
}

interface ShareTileProps {
  identity: string;
  name: string;
  hasAudio: boolean;
  muted: boolean;
  volume: number;
  subscribe: (cb: (frame: VoiceNativeBinaryFrame) => void) => () => void;
  getLatest: () => VoiceNativeBinaryFrame | undefined;
  onSelect: () => void;
  onToggleMute: (identity: string) => Promise<boolean>;
  onVolumeChange: (identity: string, v: number) => Promise<boolean>;
  /** Marks this share as "pointed at" (global cleanup on blur/quit). */
  markPointed: (identity: string) => void;
  /**
   * Floating card: the canvas fills the remaining height (the letterbox is
   * still handled by the "contain" paint).
   */
  fill?: boolean;
  /**
   * Floating card: starts a drag from the band (the parent listens to the
   * window during the action).
   */
  onHeaderDragStart?: (e: React.PointerEvent<HTMLDivElement>) => void;
  /** Extra buttons at the end of the band (e.g. "put back inline"). */
  headerExtra?: React.ReactNode;
}

/**
 * Picture area really painted in the tile ("contain"), in viewport coordinates:
 * same geometry as `getVideoContentRect` in single view.
 */
function tileContentRect(canvas: HTMLCanvasElement, frame: VoiceNativeBinaryFrame | null | undefined) {
  const rect = canvas.getBoundingClientRect();
  const nativeW = Number(canvas.dataset.nativeVideoWidth);
  const nativeH = Number(canvas.dataset.nativeVideoHeight);
  const fw = frame?.width ?? (nativeW || canvas.width);
  const fh = frame?.height ?? (nativeH || canvas.height);
  if (!fw || !fh || rect.width === 0 || rect.height === 0) return rect;
  const scale = Math.min(rect.width / fw, rect.height / fh);
  const w = fw * scale;
  const h = fh * scale;
  return { left: rect.left + (rect.width - w) / 2, top: rect.top + (rect.height - h) / 2, width: w, height: h };
}

/**
 * Tile of the mosaic mode: paints the frames of ITS sharer in its own area
 * (latest wins, one decoding at a time), carries ITS sound controls and the
 * pointing (cursor seen by the other viewers). Click = single view of this
 * share; double click on the picture = full screen.
 */
function ShareTile({ identity, name, hasAudio, muted, volume, subscribe, getLatest, onSelect, onToggleMute, onVolumeChange, markPointed, fill = false, onHeaderDragStart, headerExtra }: ShareTileProps) {
  const { t } = useTranslation();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const lastFrameRef = useRef<VoiceNativeBinaryFrame | null>(null);
  const drawingRef = useRef(false);
  const pendingRef = useRef<VoiceNativeBinaryFrame | null>(null);
  // Layer of the remote cursors, aligned with the picture area (contain).
  const cursorBoxRef = useRef<HTMLDivElement>(null);
  const cursorLayerRef = useRef<HTMLDivElement>(null);
  const cursorElCache = useRef(new Map<string, HTMLDivElement>());
  // Local audio state: the controls follow the action without a re-render of
  // the parent (the shared store stays the source of the other views).
  const [mutedLocal, setMutedLocal] = useState(muted);
  const [volLocal, setVolLocal] = useState(volume);

  // The external values may move without an interaction (adjustment by the
  // engine when loading, change from another control): synchronised during the
  // render, the pattern React recommends, already used for `audioCtl` below.
  const [lastSyncedAudio, setLastSyncedAudio] = useState({ muted, volume });
  if (lastSyncedAudio.muted !== muted || lastSyncedAudio.volume !== volume) {
    setLastSyncedAudio({ muted, volume });
    setMutedLocal(muted);
    setVolLocal(volume);
  }

  useEffect(() => {
    // Places the cursor layer on the picture area (letterboxed content).
    const syncCursorBox = () => {
      const canvas = canvasRef.current;
      const box = cursorBoxRef.current;
      if (!canvas || !box) return;
      const cssW = canvas.clientWidth;
      const cssH = canvas.clientHeight;
      const f = lastFrameRef.current;
      const fw = f?.width ?? canvas.width;
      const fh = f?.height ?? canvas.height;
      if (!fw || !fh || !cssW || !cssH) {
        box.style.left = "0"; box.style.top = "0";
        box.style.width = "100%"; box.style.height = "100%";
        return;
      }
      const scale = Math.min(cssW / fw, cssH / fh);
      const w = fw * scale;
      const h = fh * scale;
      box.style.left = `${(cssW - w) / 2}px`;
      box.style.top = `${(cssH - h) / 2}px`;
      box.style.width = `${w}px`;
      box.style.height = `${h}px`;
    };

    const paint = (frame: VoiceNativeBinaryFrame) => {
      lastFrameRef.current = frame;
      if (drawingRef.current) {
        pendingRef.current = frame;
        return;
      }
      drawingRef.current = true;
      void (async () => {
        let next: VoiceNativeBinaryFrame | null = frame;
        while (next) {
          pendingRef.current = null;
          const canvas = canvasRef.current;
          if (canvas) {
            try {
              await paintFrameToCanvas(canvas, next);
              syncCursorBox();
            } catch { /* lost frame: the next one is coming (~70 ms) */ }
          }
          next = pendingRef.current;
        }
        drawingRef.current = false;
      })();
    };

    const observer = new ResizeObserver(() => {
      syncCursorBox();
      const f = lastFrameRef.current;
      if (f) paint(f);
    });
    if (canvasRef.current) observer.observe(canvasRef.current);

    // Cached frame as soon as it is mounted: no black tile while waiting for
    // the next picture.
    const initial = getLatest();
    if (initial) paint(initial);
    const unsubscribe = subscribe(paint);
    // A change of size (mosaic switch, resize) paints the last frame again: the
    // canvas takes the displayed size at each paint.
    return () => {
      unsubscribe();
      observer.disconnect();
    };
    // `getLatest`/`subscribe` rely on refs of the parent (stable).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [identity]);

  // Remote cursors pointing at THIS share: in the mosaic too, everyone sees the
  // cursors of the other viewers on the right tile.
  useEffect(() => {
    const cache = cursorElCache.current;
    const layer = cursorLayerRef.current;
    const unsub = onCursorsChange((c) => {
      syncCursorLayer(layer, cache, c, identity);
    });
    return () => {
      unsub();
      cache.clear();
      if (layer) layer.innerHTML = "";
    };
  }, [identity]);

  // Pointing from this tile: the positions leave for THIS share (5 s watchdog
  // without movement, hidden on leaving: same rules as the single view, see
  // `CURSOR_HIDE_AFTER_MS`).
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let lastBroadcast = 0;
    let inside = false;
    let hideTimer: number | null = null;
    const clearHide = () => {
      if (hideTimer !== null) { window.clearTimeout(hideTimer); hideTimer = null; }
    };
    const onMove = (e: MouseEvent) => {
      const now = performance.now();
      const r = tileContentRect(canvas, lastFrameRef.current);
      const x = (e.clientX - r.left) / r.width;
      const y = (e.clientY - r.top) / r.height;
      if (x < 0 || x > 1 || y < 0 || y > 1) {
        if (inside) { broadcastCursorHide(identity); inside = false; }
        clearHide();
        return;
      }
      if (now - lastBroadcast < CURSOR_BROADCAST_INTERVAL) return;
      lastBroadcast = now;
      inside = true;
      broadcastCursor(x, y, identity);
      markPointed(identity);
      clearHide();
      hideTimer = window.setTimeout(() => {
        hideTimer = null;
        if (inside) { broadcastCursorHide(identity); inside = false; }
      }, CURSOR_HIDE_AFTER_MS);
    };
    const onLeave = () => {
      clearHide();
      if (inside) { broadcastCursorHide(identity); inside = false; }
    };
    canvas.addEventListener("mousemove", onMove);
    canvas.addEventListener("mouseleave", onLeave);
    const detachTouch = attachTouchSharePointer(canvas, {
      target: identity,
      contentRect: () => tileContentRect(canvas, lastFrameRef.current),
      markPointed,
      suppressClick: false, // A touch also chooses this tile.
    });
    return () => {
      detachTouch();
      canvas.removeEventListener("mousemove", onMove);
      canvas.removeEventListener("mouseleave", onLeave);
      clearHide();
      if (inside) broadcastCursorHide(identity);
    };
    // `markPointed` relies on a ref of the parent (stable).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [identity]);

  return (
    <div
      onClick={onSelect}
      className="share-tile"
      style={{
        display: 'flex', flexDirection: 'column', minWidth: 0,
        background: 'var(--color-surface-container-low)',
        borderRadius: 10, overflow: 'hidden', cursor: 'pointer',
        ...(fill ? { height: '100%' } : {}),
      }}
    >
      <div
        onPointerDown={onHeaderDragStart}
        style={{
          display: 'flex', alignItems: 'center', gap: 6, padding: '4px 8px', fontSize: 12, fontWeight: 600, color: 'var(--color-on-surface)',
          ...(onHeaderDragStart ? { cursor: 'move', touchAction: 'none' } : {}),
        }}
      >
        <ScreenIcon />
        <span style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap', flex: 1 }}>{name}</span>
        {hasAudio && (
          <>
            <button
              type="button"
              onClick={async (e) => {
                e.stopPropagation();
                const next = !mutedLocal;
                setMutedLocal(next);
                const ok = await onToggleMute(identity);
                if (!ok) setMutedLocal(!next);
              }}
              title={mutedLocal ? t("screenShare.unmuteAudio") : t("screenShare.muteAudio")}
              aria-label={mutedLocal ? t("screenShare.unmuteAudio") : t("screenShare.muteAudio")}
              className="flex items-center shrink-0"
              style={{ border: 'none', background: 'transparent', cursor: 'pointer', padding: 0, color: mutedLocal ? 'var(--color-error)' : 'var(--color-on-surface-variant)' }}
            >
              {mutedLocal ? <SpeakerMutedIcon /> : <SpeakerIcon />}
            </button>
            <input
              type="range"
              min={0}
              max={100}
              value={Math.round((mutedLocal ? 0 : volLocal) * 100)}
              onClick={(e) => e.stopPropagation()}
              onChange={async (e) => {
                const v = Number(e.target.value) / 100;
                const prevVol = volLocal;
                const prevMuted = mutedLocal;
                setVolLocal(v);
                setMutedLocal(v === 0);
                const ok = await onVolumeChange(identity, v);
                if (!ok) { setVolLocal(prevVol); setMutedLocal(prevMuted); }
              }}
              title={t("screenShare.audioVolume")}
              aria-label={t("screenShare.audioVolume")}
              className="screenshare-volume-slider shrink-0"
              style={{ width: 64 }}
            />
          </>
        )}
        {headerExtra}
      </div>
      <div className="share-tile-media" style={{ position: 'relative', width: '100%', ...(fill ? { flex: 1, minHeight: 0 } : {}) }}>
        <canvas
          ref={canvasRef}
          aria-label={name}
          onDoubleClick={(e) => {
            e.stopPropagation();
            const c = canvasRef.current;
            if (!c) return;
            toggleShareFullscreen(c);
          }}
          style={fill
            ? { width: '100%', height: '100%', background: LETTERBOX_BLACK, display: 'block', touchAction: 'none' }
            : { width: '100%', aspectRatio: '16 / 9', background: LETTERBOX_BLACK, display: 'block', touchAction: 'none' }}
        />
        <div ref={cursorBoxRef} style={{ position: 'absolute', left: 0, top: 0, width: '100%', height: '100%', pointerEvents: 'none', overflow: 'hidden' }}>
          <div ref={cursorLayerRef} style={{ position: 'absolute', inset: 0 }} />
        </div>
        <button
          type="button"
          className="ss-expand absolute flex items-center justify-center rounded-full"
          title={t("chat.fullscreen")}
          aria-label={t("chat.fullscreen")}
          onClick={(e) => { e.stopPropagation(); if (canvasRef.current) toggleShareFullscreen(canvasRef.current); }}
          style={{ right: 10, bottom: 10, width: 38, height: 38, border: 'none', background: 'rgba(0,0,0,0.5)', color: 'white', zIndex: 200 }}
        >
          <ExpandIcon />
        </button>
      </div>
    </div>
  );
}

/** "Detach" icon (floating card): frame + outgoing arrow. */
function FloatIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
      <rect x="3" y="6" width="13" height="13" rx="2" />
      <path d="M21 3v6" />
      <path d="M15 9l6-6" />
    </svg>
  );
}

/** "Put back inline" icon: corners pointing inwards. */

/**
 * The shared stage reuses the sound, volume, full screen and pointing of the share.
 */
export function MeetingScreenTile({ identity, name, hasAudio, onSelect }: { identity: string; name: string; hasAudio: boolean; onSelect: () => void }) {
  const [audio, setAudio] = useState(() => screenShareAudioState(identity));
  const latest = useRef<VoiceNativeBinaryFrame | undefined>(undefined);
  useEffect(() => {
    let alive = true;
    let stop: (() => void) | undefined;
    let revision = 0;
    void onVoiceNativeShareAudio((event) => {
      if (!alive || event.sender !== identity) return;
      revision++;
      const value = { muted: event.muted, volume: event.volume };
      shareAudioState.set(identity, value); setAudio(value);
    }).then((cleanup) => { if (alive) stop = cleanup; else cleanup(); }).catch(() => {});
    const before = revision;
    void getVoiceNativeShareAudioState(identity).then((value) => {
      if (alive && revision === before) { shareAudioState.set(identity, value); setAudio(value); }
    }).catch(() => {});
    return () => { alive = false; stop?.(); };
  }, [identity]);
  const subscribe = useCallback((callback: (frame: VoiceNativeBinaryFrame) => void) => subscribeVideoFrames(identity, (frame) => { latest.current = frame; callback(frame); }), [identity]);
  const mute = async () => {
    try { return await setVoiceNativeShareAudioMuted(identity, !screenShareAudioState(identity).muted); }
    catch { return false; }
  };
  const volume = async (_identity: string, value: number) => {
    try {
      const changed = await setVoiceNativeShareAudioVolume(identity, value);
      if (screenShareAudioState(identity).muted !== (value === 0)) await setVoiceNativeShareAudioMuted(identity, value === 0);
      return changed;
    } catch { return false; }
  };
  return <><ShareViewStyles /><ShareTile identity={identity} name={name} hasAudio={hasAudio} muted={audio.muted} volume={audio.volume} subscribe={subscribe} getLatest={() => latest.current} onSelect={onSelect} onToggleMute={mute} onVolumeChange={volume} markPointed={() => {}} fill /></>;
}

/**
 * Styles shared by both modes (ripples, full screen button, tiles), rendered in
 * both branches since the single view is unmounted when floating.
 */
function ShareViewStyles() {
  return (
    <style>{`
      @keyframes sion-ripple-viewer {
        0%   { transform: translate(-50%, -50%) scale(0.4); opacity: 0.85; }
        100% { transform: translate(-50%, -50%) scale(3);   opacity: 0; }
      }
      /* Bouton plein écran posé sur la vidéo : révélé au survol de la
         zone, toujours visible au clavier et sur tactile (pas de hover). */
      .ss-expand { opacity: 0; transition: opacity 160ms ease; }
      .screen-share-viewer:hover .ss-expand,
      .share-tile-media:hover .ss-expand,
      .ss-expand:focus-visible { opacity: 1; }
      .screen-share-viewer:fullscreen, .share-tile-media:fullscreen {
        width: 100vw !important; height: 100vh !important;
        max-height: none !important; display: flex; align-items: center;
        justify-content: center; background: ${LETTERBOX_BLACK};
      }
      .screen-share-viewer:fullscreen > canvas, .share-tile-media:fullscreen > canvas {
        width: 100% !important; height: 100% !important;
        max-width: none !important; max-height: none !important;
        object-fit: contain; --sion-share-max-height: 100vh !important;
      }
      :fullscreen .ss-expand { opacity: 1; }
      @media (hover: none) { .ss-expand { opacity: 1; } }
      /* Tuile mosaïque / carte flottante : bordure éclaircie au survol —
         indique qu'elle est cliquable (clic = vue simple sur ce partage). */
      .share-tile { border: 1px solid var(--color-outline-variant); transition: border-color 150ms ease; }
      .share-tile:hover { border-color: var(--color-outline); }
    `}</style>
  );
}

export function ScreenShareView() {
  const { t } = useTranslation();
  // The shares come from the native participants (`isScreenSharing`) and the
  // pixels from the native frame transport (JPEG), painted outside React in a
  // canvas.
  const nativeParticipants = useLiveKitStore((s) => s.participants);
  const connectedVoiceChannel = useAppStore((s) => s.connectedVoiceChannel);
  // Height of the share area: set with the handle under the video, kept in
  // `sion-layout` (restored when the app loads).
  const shareViewMaxVh = useLayoutStore((s) => s.shareViewMaxVh);
  const setShareViewMaxVh = useLayoutStore((s) => s.setShareViewMaxVh);
  const resetShareViewMaxVh = useLayoutStore((s) => s.resetShareViewMaxVh);
  const streams = useMeetingStreams();
  const meeting = useVideoMeetingStore();
  const detachedKeys = selectedMeetingStreams(streams, meeting.selection).map((s) => s.key);
  const nativeShares: ScreenShareInfo[] = useMemo(() => {
    return nativeParticipants
      .filter((p) => p.isScreenSharing)
      .map((p) => {
        const nativeName = p.name?.trim();
        const participantName = nativeName && !/^@[^:]+:[^:]+(?::.+)?$/.test(nativeName)
          ? nativeName
          : resolveNativeDisplayName(p.identity, connectedVoiceChannel);
        return {
          participantIdentity: p.identity,
          participantName,
          // Presence given by the native engine (ScreenshareAudio track);
          // muting goes through `voice_native_set_screenshare_audio_muted`.
          hasAudio: p.isScreenSharingAudio ?? false,
        };
      });
  }, [connectedVoiceChannel, nativeParticipants]);
  // All concurrent shares in the channel; `selectedId` is the viewer's pick.
  const [selectedId, setSelectedId] = useState<string | null>(null);
  // Mosaic mode: all the share tiles side by side (≥ 2 shares).
  const [mosaic, setMosaic] = useState(false);
  const activeShares = nativeShares;
  const [clicks, setClicks] = useState<RemoteCursorClick[]>([]);
  // Content-area box (inside the video element, after object-contain) in
  // coordinates relative to `containerRef`. Used to position the cursor +
  // ripple overlays so they track the actual pixels of the shared screen,
  // not the letterbox bars. Null until the first measurement.
  const [contentBox, setContentBox] = useState<{ left: number; top: number; width: number; height: number } | null>(null);
  const containerRef = useRef<HTMLDivElement>(null);

  // Derive the active share from the viewer's pick, auto-falling back to the
  // first available one when their pick is gone — no effect needed.
  const activeShare = activeShares.find((s) => s.participantIdentity === selectedId) ?? activeShares[0] ?? null;
  const activeIdentity = activeShare?.participantIdentity ?? null;
  // Phone: neither native PiP nor a floating card (the system and the room do
  // not allow it); "hide the video" is more useful.
  const isMobile = useIsMobile();
  // Hidden video: the server no longer sends it, which saves data and battery;
  // the sound of the share goes on.
  const videoMasquee = useVideoMasqueeStore((st) => !!activeIdentity && st.masquees.has(activeIdentity));
  const basculerVideo = useVideoMasqueeStore((st) => st.basculer);

  // Share detached in the floating window of the application.
  const partageDetache = !!activeIdentity && meeting.mode === "internal" && detachedKeys.includes(activeIdentity);
  const shareDock = partageDetache ? "floating" : "inline";
  const toggleShareDock = () => { if (meeting.mode === "closed") showVideoMeeting(streams); else closeVideoMeeting(); };

  // Cache of the last native frames (binary, per sender) + mirror of the active
  // identity for the event callback (single subscription). The canvas is
  // painted outside React: no data URL/base64 nor re-render at each picture.
  const framesRef = useRef(new Map<string, VoiceNativeBinaryFrame>());
  const activeRef = useRef<string | null>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // Shares pointed at during this session: allows cleaning everything at the
  // sharers (blur, minimise, close), including their old versions, which only
  // accept TARGETED hiding.
  const pointedTargetsRef = useRef<Set<string>>(new Set());
  // Subscribers per sender (tiles of the mosaic mode): each received frame goes
  // to its tile, besides the `framesRef` cache.
  const frameSubscribersRef = useRef(new Map<string, Set<(f: VoiceNativeBinaryFrame) => void>>());
  const subscribeFrames = useCallback((sender: string, cb: (f: VoiceNativeBinaryFrame) => void) => {
    let set = frameSubscribersRef.current.get(sender);
    if (!set) {
      set = new Set();
      frameSubscribersRef.current.set(sender, set);
    }
    set.add(cb);
    return () => {
      const s = frameSubscribersRef.current.get(sender);
      if (!s) return;
      s.delete(cb);
      if (s.size === 0) frameSubscribersRef.current.delete(sender);
    };
  }, []);
  const paintLatestRef = useRef<() => void>(() => {});
  // Measure of the latency from reception to pixels. All in refs, log throttled
  // to every 5 s, no re-render.
  const latRef = useRef({ count: 0, sum: 0, start: 0, lastLog: 0 });

  // Mirror of the active identity for the event callback (single subscription):
  // in an effect, not during the render.
  useEffect(() => {
    activeRef.current = activeIdentity;
  });

  // Saturation of the main thread (diagnostics): tasks >50 ms over 10 s. Placed
  // before any early return: measured as a viewer and as a sharer. If the main
  // thread is saturated, EVERYTHING stutters on both sides.
  useEffect(() => {
    // Saturation diagnostics, DEV only: in production, a PerformanceObserver +
    // a 10 s interval that serve nothing are noise (and one more timer).
    if (!import.meta.env.DEV) return;
    let count = 0;
    let total = 0;
    let max = 0;
    let po: PerformanceObserver | null = null;
    try {
      po = new PerformanceObserver((list) => {
        for (const e of list.getEntries()) {
          count++;
          total += e.duration;
          if (e.duration > max) max = e.duration;
        }
      });
      po.observe({ entryTypes: ["longtask"] });
    } catch { /* not supported */ }
    const timer = setInterval(() => {
      if (count > 0) {
        console.info(
          `[Sion][Perf] main-thread: ${count} longtasks/10s, total ${total.toFixed(0)}ms, max ${max.toFixed(0)}ms`,
        );
      }
      count = 0;
      total = 0;
      max = 0;
    }, 10000);
    return () => {
      po?.disconnect();
      clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    if (partageDetache) {
      // The floating window is then the only one to show this share: closing
      // this stream avoids receiving and decoding the same pictures twice. It
      // opens again on the way back to the view.
      const canvas = canvasRef.current;
      if (canvas) canvas.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
      return;
    }
    let cancelled = false;
    let unsubStopped: (() => void) | null = null;
    let drawing = false;
    let requested = false;
    let lastPainted: VoiceNativeBinaryFrame | null = null;

    const paint = () => {
      requested = true;
      if (drawing) return;
      drawing = true;
      void (async () => {
        while (requested && !cancelled) {
          requested = false;
          const sender = activeRef.current;
          const frame = sender ? framesRef.current.get(sender) : undefined;
          if (!frame || frame === lastPainted) continue;
          const bytes = frame.jpeg.buffer.slice(
            frame.jpeg.byteOffset,
            frame.jpeg.byteOffset + frame.jpeg.byteLength,
          ) as ArrayBuffer;
          let decoded: Awaited<ReturnType<typeof decodeNativeJpeg>> | null = null;
          try {
            decoded = await decodeNativeJpeg(bytes);
            if (!cancelled && activeRef.current === sender && canvasRef.current) {
              const canvas = canvasRef.current;
              canvas.dataset.nativeVideoWidth = String(frame.width);
              canvas.dataset.nativeVideoHeight = String(frame.height);
              // The compositor may filter the canvas softly when it has to
              // shrink it (1440p+ share shown in 1080p). The surface therefore
              // takes the DISPLAYED size (in physical pixels) and the reduction
              // is done here with drawImage + imageSmoothingQuality: the
              // compositor stays at 1:1 and the text sharp.
              const dpr = window.devicePixelRatio || 1;
              const cssW = canvas.clientWidth || frame.width / dpr;
              const bw = Math.max(2, Math.round(cssW * dpr));
              const bh = Math.max(2, Math.round((bw * frame.height) / frame.width));
              if (canvas.width !== bw || canvas.height !== bh) {
                canvas.width = bw;
                canvas.height = bh;
              }
              const ctx = canvas.getContext("2d", { alpha: false });
              if (ctx) {
                ctx.imageSmoothingEnabled = true;
                ctx.imageSmoothingQuality = "high";
                ctx.drawImage(decoded.source, 0, 0, bw, bh);
              }
              lastPainted = frame;
              const now = performance.now();
              const lat = latRef.current;
              if (lat.start === 0) lat.start = now;
              lat.count += 1;
              lat.sum += now - frame.receivedAt;
              if (now - lat.lastLog > 5000) {
                console.info(
                  `[Sion][partage-natif] canvas: ${(lat.count / ((now - lat.start) / 1000)).toFixed(1)} im/s, ` +
                  `réception→pixels ${(lat.sum / lat.count).toFixed(0)} ms`,
                );
                latRef.current = { count: 0, sum: 0, start: now, lastLog: now };
              }
            }
          } catch (err) {
            console.warn("[Sion][partage-natif] décodage JPEG impossible:", err);
          } finally {
            decoded?.close();
          }
        }
      })().finally(() => {
        drawing = false;
        if (requested && !cancelled) paint();
      });
    };
    paintLatestRef.current = paint;
    import("../../services/voiceNativeService").then((native) => {
      if (cancelled) return;
      native.onVoiceNativeFrameStopped((s) => {
        framesRef.current.delete(s.sender);
        if (activeRef.current === s.sender && canvasRef.current) {
          canvasRef.current.getContext("2d")?.clearRect(0, 0, canvasRef.current.width, canvasRef.current.height);
        }
      }).then((u) => { unsubStopped = u; }).catch(() => {});
    }).catch(() => {});
    const closeVideo = connectVoiceNativeVideoStream((frame) => {
      // The webcams use the same transport, with distinct keys. Their cache and
      // rendering belong to CameraStream.
      if (frame.sender.startsWith("camera:")) return;
      framesRef.current.set(frame.sender, frame);
      // Sent to the subscribed tiles (mosaic mode): a failing subscriber must
      // not break the stream of the others.
      const subs = frameSubscribersRef.current.get(frame.sender);
      if (subs) {
        for (const cb of subs) {
          try { cb(frame); } catch { /* isolated tile */ }
        }
      }
      // The single view is only painted when its canvas is mounted: with a
      // floating card, decoding here would serve nothing (the card has its own
      // painter through `subscribeFrames`).
      if (activeRef.current === frame.sender && canvasRef.current) paint();
    });
    return () => {
      cancelled = true;
      paintLatestRef.current = () => {};
      closeVideo();
      unsubStopped?.();
    };
    // `mosaic` / `shareDock`: each switch mounts/unmounts the canvas of the
    // single view. Start with a new `lastPainted`, or the cached frame would
    // count as "already painted" and the screen would stay black when coming
    // back from the mosaic or the floating card.
  }, [mosaic, shareDock, partageDetache]);

  // Change of active share (mosaic or floating card included): apply the cached
  // frame at once, or the screen stays black until the next frame.
  useEffect(() => {
    if (!canvasRef.current) return;
    paintLatestRef.current();
  }, [activeIdentity, mosaic, shareDock, partageDetache]);

  // No active share any more: purge the cached JPEGs (otherwise they stay until
  // the next share session) and clear the canvas.
  useEffect(() => {
    if (nativeShares.length > 0) return;
    framesRef.current.clear();
    const canvas = canvasRef.current;
    if (canvas) canvas.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
  }, [nativeShares.length]);

  // Audio control widgets, re-synced from the local per-share state when the
  // active share changes (each sharer keeps their own mute/volume). Adjusting
  // state during render is React's sanctioned alternative to a
  // setState-in-effect.
  const [audioCtl, setAudioCtl] = useState<{ id: string | null; muted: boolean; volume: number }>({ id: null, muted: false, volume: 1 });
  // Re-render bump after the audio was adjusted from the engine (see the effect
  // below).
  const [, setAudioSeedTick] = useState(0);
  if (audioCtl.id !== activeIdentity) {
    const st = activeIdentity ? screenShareAudioState(activeIdentity) : { muted: false, volume: 1 };
    setAudioCtl({ id: activeIdentity, muted: st.muted, volume: st.volume });
  }
  const audioMuted = audioCtl.muted;
  const audioVolume = audioCtl.volume;

  // Subscribe to remote cursors only while a share is visible. Positions are
  // written straight to the DOM (no setState: see `syncCursorLayer`).
  const cursorLayerRef = useRef<HTMLDivElement>(null);
  const cursorElCache = useRef(new Map<string, HTMLDivElement>());
  useEffect(() => {
    const cache = cursorElCache.current;
    const layer = cursorLayerRef.current;
    if (!activeIdentity) {
      cache.clear();
      if (layer) layer.innerHTML = "";
      return;
    }
    const unsub = onCursorsChange((c) => {
      cursorRenderCount++;
      const now = performance.now();
      if (now - cursorRenderWindowStart > 5000) {
        if (cursorRenderCount > 0) {
          console.info(`[Sion][Cursor] rendu ~${(cursorRenderCount / ((now - cursorRenderWindowStart) / 1000)).toFixed(0)}/s`);
        }
        cursorRenderCount = 0;
        cursorRenderWindowStart = now;
      }
      syncCursorLayer(layer, cache, c, activeIdentity);
    });
    return () => {
      unsub();
      cache.clear();
      if (layer) layer.innerHTML = "";
    };
  }, [activeIdentity]);

  // Subscribe to click ripples — ephemeral, auto-swept after CLICK_TTL_MS.
  useEffect(() => {
    if (!activeIdentity) return;
    const unsub = onCursorClick((click) => {
      setClicks((prev) => [...prev, click]);
    });
    const sweep = setInterval(() => {
      const now = Date.now();
      setClicks((prev) => prev.filter((c) => c.expiresAt > now));
    }, 300);
    return () => { unsub(); clearInterval(sweep); setClicks([]); };
  }, [activeIdentity]);

  // Capture local cursor and broadcast normalised coords. Throttled to
  // CURSOR_BROADCAST_HZ so the data channel stays light. The element is the
  // canvas of the JPEG frames (object-contain geometry).
  useEffect(() => {
    if (!activeIdentity) return;
    const media = canvasRef.current;
    if (!media) return;
    const video = media;

    let lastBroadcast = 0;
    let insideVideo = false;

    // Watchdog: without a new position for 5 s (pointer still, or window left
    // without a reliable `leave`/blur), a hide is sent so that the arrow does
    // not stay frozen on the screen of the sharer. Pushed back at each position
    // sent.
    let hideTimer: number | null = null;
    const armHideTimer = () => {
      if (hideTimer !== null) window.clearTimeout(hideTimer);
      hideTimer = window.setTimeout(() => {
        hideTimer = null;
        if (insideVideo) {
          broadcastCursorHide(activeIdentity);
          insideVideo = false;
        }
      }, CURSOR_HIDE_AFTER_MS);
    };
    const clearHideTimer = () => {
      if (hideTimer !== null) {
        window.clearTimeout(hideTimer);
        hideTimer = null;
      }
    };

    // Hiding "everywhere": targets all the shares pointed at during the session
    // (the sharers on an old version only understand targeted hides), then an
    // untargeted hide for the recent versions. Used on blur / minimise / close.
    const hideEverywhere = () => {
      if (pointedTargetsRef.current.size > 0) {
        for (const t of pointedTargetsRef.current) broadcastCursorHide(t);
        pointedTargetsRef.current.clear();
      }
      broadcastCursorHide();
    };
    // getBoundingClientRect() forces a synchronous layout: at 60-120 Hz of
    // pointer events on a tree dirtied by re-renders, it stalls the thread
    // (jerky sending at the source). 50 ms cache: during a resize, 50 ms of
    // delay cannot be noticed.
    let cachedRect: ReturnType<typeof getVideoContentRect> | null = null;
    let cachedRectAt = 0;
    const getRect = () => {
      const now = performance.now();
      if (!cachedRect || now - cachedRectAt > 50) {
        cachedRect = getVideoContentRect(video);
        cachedRectAt = now;
      }
      return cachedRect;
    };

    const onMove = (e: MouseEvent) => {
      if (e instanceof PointerEvent && e.pointerType !== "mouse") return;
      const now = performance.now();
      const rect = getRect();
      const x = (e.clientX - rect.left) / rect.width;
      const y = (e.clientY - rect.top) / rect.height;
      if (x < 0 || x > 1 || y < 0 || y > 1) {
        // Leaving: ALWAYS signalled at once, never throttled. A leave swallowed
        // by the throttle (fast pointer, <16 ms) left a ghost cursor stuck to
        // the edge until the TTL.
        if (insideVideo) {
          broadcastCursorHide(activeIdentity);
          insideVideo = false;
          lastBroadcast = now;
        }
        clearHideTimer();
        return;
      }
      if (now - lastBroadcast < CURSOR_BROADCAST_INTERVAL) return;
      insideVideo = true;
      lastBroadcast = now;
      broadcastCursor(x, y, activeIdentity);
      pointedTargetsRef.current.add(activeIdentity);
      // As long as the pointer moves here, the automatic hiding is pushed back.
      armHideTimer();
    };

    const onLeave = () => {
      clearHideTimer();
      if (insideVideo) { broadcastCursorHide(activeIdentity); insideVideo = false; }
    };
    // Pointer events are more reliable than `mouseleave` with WebKit when
    // overlays/buttons sit above the canvas. The window-level fallback covers
    // leaving the app without a final canvas event.
    const onWindowOut = (e: MouseEvent) => {
      const target = e.target as Node | null;
      const related = e.relatedTarget as Node | null;
      if (!related || !target || !video.contains(related)) onLeave();
    };
    const onDocumentPointerMove = (e: PointerEvent) => {
      // Leaving the canvas for the toolbar/chat keeps the pointer inside the
      // document, so no `document.mouseleave` is emitted. Check containment
      // on every document-level move to clear the remote cursor immediately.
      if (insideVideo && !video.contains(e.target as Node)) onLeave();
    };

    // Leaving the app (another app, minimise, close/restart): nothing is
    // pointed at any more, so the user's OWN cursor is hidden everywhere at
    // once, or a ghost arrow would stay on the screen of the sharer (its old
    // version only has the 60 s TTL as a safety net).
    const onAppAway = () => {
      clearHideTimer();
      insideVideo = false;
      hideEverywhere();
    };

    // Single-click = "point here" ripple (broadcast to sharer + peers).
    // Double-click = toggle fullscreen (YouTube-style). We DON'T send a
    // ripple on dblclick — the browser fires both click and dblclick, but
    // we swallow the 2nd click inside the 300 ms dblclick window.
    let lastClickAt = 0;
    const DBLCLICK_WINDOW = 300;
    const onClick = (e: MouseEvent) => {
      const rect = getRect();
      const x = (e.clientX - rect.left) / rect.width;
      const y = (e.clientY - rect.top) / rect.height;
      if (x < 0 || x > 1 || y < 0 || y > 1) return;
      e.preventDefault();
      e.stopPropagation();
      const now = performance.now();
      if (now - lastClickAt < DBLCLICK_WINDOW) {
        // Part of a double-click → let the dblclick handler take over.
        lastClickAt = 0;
        return;
      }
      lastClickAt = now;
      // Slight delay: if a 2nd click arrives within DBLCLICK_WINDOW, it's a
      // double-click and we skip the ripple. Otherwise fire it after the
      // window so we never ripple on an intended double-click.
      setTimeout(() => {
        if (performance.now() - lastClickAt < DBLCLICK_WINDOW / 2) {
          // A 2nd click arrived — dblclick will handle it, skip ripple.
          return;
        }
        broadcastCursorClick(x, y, activeIdentity);
      }, DBLCLICK_WINDOW);
    };

    const onDblClick = (e: MouseEvent) => {
      e.preventDefault();
      e.stopPropagation();
      toggleShareFullscreen(video);
    };

    // Hidden window: treated like leaving the app.
    const onVisibility = () => { if (document.hidden) onAppAway(); };

    video.addEventListener("mousemove", onMove as EventListener);
    video.addEventListener("pointermove", onMove as EventListener);
    video.addEventListener("mouseleave", onLeave);
    video.addEventListener("pointerleave", onLeave);
    video.addEventListener("pointerout", onWindowOut as EventListener);
    video.addEventListener("click", onClick as EventListener);
    video.addEventListener("dblclick", onDblClick as EventListener);
    const detachTouch = attachTouchSharePointer(video, {
      target: activeIdentity,
      contentRect: () => getVideoContentRect(video),
      markPointed: (identity) => { pointedTargetsRef.current.add(identity); },
    });
    window.addEventListener("blur", onAppAway);
    window.addEventListener("pagehide", onAppAway);
    window.addEventListener("mouseout", onWindowOut);
    // Leaving the window by another way than the video (e.g. a fast exit
    // without a reliable mouseleave on the video): the document always sees it.
    document.addEventListener("mouseleave", onLeave);
    document.addEventListener("pointermove", onDocumentPointerMove);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      detachTouch();
      video.removeEventListener("mousemove", onMove as EventListener);
      video.removeEventListener("pointermove", onMove as EventListener);
      video.removeEventListener("mouseleave", onLeave);
      video.removeEventListener("pointerleave", onLeave);
      video.removeEventListener("pointerout", onWindowOut as EventListener);
      video.removeEventListener("click", onClick as EventListener);
      video.removeEventListener("dblclick", onDblClick as EventListener);
      window.removeEventListener("blur", onAppAway);
      window.removeEventListener("pagehide", onAppAway);
      window.removeEventListener("mouseout", onWindowOut);
      document.removeEventListener("mouseleave", onLeave);
      document.removeEventListener("pointermove", onDocumentPointerMove);
      document.removeEventListener("visibilitychange", onVisibility);
      clearHideTimer();
      // Unmount / change of active share: the user's cursor must stay on
      // nobody's screen.
      hideEverywhere();
    };
    // `mosaic` / `shareDock`: when the single view is not mounted (mosaic or
    // floating card), the effect runs again to move the listeners to the right
    // element, and the cleanup above hides the user's cursor on entering.
  }, [activeIdentity, mosaic, shareDock]);

  // Track the content-area box so the absolute-positioned overlays (cursors,
  // click ripples) sit exactly over the pixels the sharer captured, not over
  // the letterbox bars. The native canvas changes its dimensions at the first
  // frame; the frames then keep the same ratio within a publication.
  // useLayoutEffect to avoid a single-frame flash of overlays positioned
  // against stale measurements.
  useLayoutEffect(() => {
    if (!activeIdentity) { setContentBox(null); return; }
    const media = canvasRef.current;
    const container = containerRef.current;
    if (!media || !container) return;

    const measure = () => {
      const m = canvasRef.current;
      const c = containerRef.current;
      if (!m || !c) return;
      const rect = getVideoContentRect(m);
      const parent = c.getBoundingClientRect();
      setContentBox({
        left: rect.left - parent.left,
        top: rect.top - parent.top,
        width: rect.width,
        height: rect.height,
      });
    };

    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(media);
    ro.observe(container);
    const timer = window.setInterval(measure, 500);
    return () => { ro.disconnect(); window.clearInterval(timer); };
  }, [activeIdentity, mosaic, shareDock]);

  /**
   * Mutes/unmutes the sound of a share, the active one or a mosaic tile.
   * Returns false when the engine refused, so that the caller undoes its
   * optimistic state.
   */
  const handleToggleAudioMute = async (identity: string): Promise<boolean> => {
    const st = screenShareAudioState(identity);
    const next = !st.muted;
    shareAudioState.set(identity, { ...st, muted: next });
    if (identity === activeIdentity) setAudioCtl((c) => ({ ...c, muted: next }));
    try {
      // The (un)subscription of the ScreenshareAudio track goes through the
      // Rust engine; the local state stays the source of truth of the icons.
      await setVoiceNativeShareAudioMuted(identity, next);
      return true;
    } catch {
      // Engine unreachable: the UI must not lie, so the toggle is undone.
      shareAudioState.set(identity, st);
      if (identity === activeIdentity) setAudioCtl((c) => ({ ...c, muted: st.muted }));
      return false;
    }
  };

  /**
   * Sets the local volume of a share (0 = mute; raising it unmutes), per
   * identity, with the same guarantees as the mute above.
   */
  const handleVolumeChange = async (identity: string, v: number): Promise<boolean> => {
    const st = screenShareAudioState(identity);
    const shouldMute = v === 0;
    const muteChanged = shouldMute !== st.muted;
    shareAudioState.set(identity, { ...st, volume: v, muted: shouldMute });
    if (identity === activeIdentity) setAudioCtl((c) => ({ ...c, volume: v, muted: shouldMute }));
    try {
      await setVoiceNativeShareAudioVolume(identity, v);
      // The LiveKit subscription only changes on the 0 ↔ volume transitions.
      // The moves of the cursor in between only drive the gain.
      if (muteChanged) await setVoiceNativeShareAudioMuted(identity, shouldMute);
      return true;
    } catch {
      shareAudioState.set(identity, st);
      if (identity === activeIdentity) setAudioCtl((c) => ({ ...c, volume: st.volume, muted: st.muted }));
      return false;
    }
  };

  // Aligns the JS mirror with the real state of the engine. The engine keeps
  // its mutes/volumes PER SHARE, not the JS memory, which may lose them on a
  // full reload (the module runs again, the map `shareAudioState` starts
  // empty). Without this, the UI would show "not muted / full volume" for a
  // track still muted in the engine. Runs at EACH render, guarded by `has()` +
  // "in flight": does nothing once everything is known, any missing entry is
  // read again (never over a user setting, which creates the entry).
  const audioFetchInflightRef = useRef<Set<string>>(new Set());
  // Failures counted per share: outside a native session, stop after a few
  // attempts instead of fetching at each render.
  const audioFetchAttemptsRef = useRef<Map<string, number>>(new Map());
  useEffect(() => {
    for (const s of nativeShares) {
      const id = s.participantIdentity;
      if (
        shareAudioState.has(id)
        || audioFetchInflightRef.current.has(id)
        || (audioFetchAttemptsRef.current.get(id) ?? 0) >= 3
      ) continue;
      audioFetchInflightRef.current.add(id);
      void getVoiceNativeShareAudioState(id).then((st) => {
        if (!shareAudioState.has(id)) {
          shareAudioState.set(id, { muted: st.muted, volume: st.volume });
        }
        const cur = shareAudioState.get(id);
        if (cur && activeRef.current === id) {
          setAudioCtl({ id, muted: cur.muted, volume: cur.volume });
        }
        setAudioSeedTick((n) => n + 1);
      }).catch(() => {
        audioFetchAttemptsRef.current.set(id, (audioFetchAttemptsRef.current.get(id) ?? 0) + 1);
      }).finally(() => {
        audioFetchInflightRef.current.delete(id);
      });
    }
  });

  // The sound of the share (mute/volume) may be changed from elsewhere: the
  // view follows the engine, otherwise the two displays drift apart.
  useEffect(() => {
    let alive = true;
    let unlisten: (() => void) | undefined;
    void onVoiceNativeShareAudio((ev) => {
      if (!alive) return;
      shareAudioState.set(ev.sender, { muted: ev.muted, volume: ev.volume });
      if (activeRef.current === ev.sender) {
        setAudioCtl({ id: ev.sender, muted: ev.muted, volume: ev.volume });
      }
      setAudioSeedTick((n) => n + 1);
    }).then((fn) => {
      if (alive) unlisten = fn;
      else fn();
    });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  /**
   * Full screen from the button of the tab bar (same logic as the double click
   * on the video).
   */
  const handleToggleFullscreen = () => {
    const video = canvasRef.current;
    if (!video) return;
    toggleShareFullscreen(video);
  };

  // Carousel navigation between concurrent shares (wraps around).
  const activeIndex = activeShares.findIndex((s) => s.participantIdentity === activeIdentity);
  const goToShare = (delta: number) => {
    if (activeShares.length < 2) return;
    const base = activeIndex < 0 ? 0 : activeIndex;
    const next = (base + delta + activeShares.length) % activeShares.length;
    setSelectedId(activeShares[next].participantIdentity);
  };

  if (!activeShare) return null;

  // Only show ripples EXPLICITLY pointing at the share we're currently
  // watching (the cursors are filtered in `syncCursorLayer`). Coords are
  // relative to one share; a viewer hovering another sharer's tab would
  // otherwise paint on top of this one. Untargeted events (pre-1.4.8
  // senders) are dropped — rendering them on every share at once is worse
  // than not rendering them at all.
  const visibleClicks = clicks.filter((c) => !!c.target && c.target === activeIdentity);

  const detached = new Set(meeting.mode === "internal" ? detachedKeys : []);
  const mosaicShares = activeShares.filter((s) => !detached.has(s.participantIdentity));

  return (
    <div className="bg-black flex flex-col items-center border-b border-[var(--color-border)]">
      {/* Styles of both modes (ripples, full screen button, tiles), at the root
          level: the container of the single view is unmounted in mosaic mode,
          the `.share-tile` rules must stay mounted. */}
      <ShareViewStyles />
      {/* Browser-like tab bar, always visible. The ACTIVE tab carries its own
          controls (sound + volume + full screen) in its frame: with several
          shares, nothing floats on the right where it would seem to belong to
          the last tab. */}
      <div className="w-full flex items-center" style={{ background: 'var(--color-surface-container-low)' }}>
        {activeShares.map((s) => {
          const isActive = s.participantIdentity === activeIdentity;
          // In mosaic mode, no tab is "selected" (the active tile shows it);
          // the sound controls live in the tiles.
          const showActive = isActive && !mosaic;
          // Reflect this share's audio state: live for the active one,
          // stored for the others. Lets each tab show 🔊 vs 🔇.
          const tabMuted = isActive ? audioMuted : screenShareAudioState(s.participantIdentity).muted;
          return (
            <div
              key={s.participantIdentity}
              className="flex-1 min-w-0 flex items-center text-sm px-4 py-2 transition-colors"
              style={{
                background: showActive ? 'var(--color-surface-container-high)' : 'transparent',
                color: showActive ? 'var(--color-on-surface)' : 'var(--color-on-surface-variant)',
                fontWeight: showActive ? 600 : 400,
                borderBottom: showActive ? '2px solid var(--color-primary)' : '2px solid transparent',
                borderRight: '1px solid var(--color-outline-variant)',
              }}
            >
              <button
                type="button"
                onClick={() => {
                  // Choosing a tab = back to the single view of this share,
                  // except with the floating card: the card is SWAPPED without
                  // leaving the mosaic.
                  setSelectedId(s.participantIdentity);
                  if (shareDock !== "floating") setMosaic(false);
                }}
                title={s.participantName}
                className="flex-1 min-w-0 flex items-center gap-2"
                style={{ border: 'none', background: 'transparent', cursor: 'pointer', padding: 0, font: 'inherit', color: 'inherit', textAlign: 'left' }}
              >
                <ScreenIcon />
                <span className="truncate">{s.participantName}</span>
                {/* Sound state of the tabs without controls; the active tab in
                    single view carries the interactive controls, no duplicate. */}
                {s.hasAudio && !showActive && (
                  <span style={{ color: tabMuted ? 'var(--color-error)' : undefined, display: 'flex', flexShrink: 0 }}>
                    {tabMuted ? <SpeakerMutedIcon /> : <SpeakerIcon />}
                  </span>
                )}
              </button>
              {showActive && (
                <span className="flex items-center gap-2.5 pl-3 shrink-0">
                  {s.hasAudio && (
                    <>
                      <button
                        type="button"
                        onClick={() => { if (activeIdentity) void handleToggleAudioMute(activeIdentity); }}
                        title={audioMuted ? t("screenShare.unmuteAudio") : t("screenShare.muteAudio")}
                        aria-label={audioMuted ? t("screenShare.unmuteAudio") : t("screenShare.muteAudio")}
                        className="flex items-center transition-colors"
                        style={{
                          border: 'none', background: 'transparent', cursor: 'pointer', padding: 0,
                          color: audioMuted ? 'var(--color-error)' : 'var(--color-on-surface)',
                        }}
                      >
                        {audioMuted ? <SpeakerMutedIcon /> : <SpeakerIcon />}
                      </button>
                      <input
                        type="range"
                        min={0}
                        max={100}
                        value={Math.round((audioMuted ? 0 : audioVolume) * 100)}
                        onChange={(e) => { if (activeIdentity) void handleVolumeChange(activeIdentity, Number(e.target.value) / 100); }}
                        title={t("screenShare.audioVolume")}
                        aria-label={t("screenShare.audioVolume")}
                        className="screenshare-volume-slider"
                        style={{ width: 72 }}
                      />
                    </>
                  )}
                </span>
              )}
            </div>
          );
        })}
        {activeShares.length > 1 && (
          <button
            type="button"
            onClick={() => setMosaic((m) => !m)}
            title={t("screenShare.mosaic")}
            aria-label={t("screenShare.mosaic")}
            aria-pressed={mosaic}
            className="flex items-center transition-colors shrink-0"
            style={{
              marginLeft: 'auto', padding: '0 10px', alignSelf: 'stretch',
              border: 'none', borderLeft: '1px solid var(--color-outline-variant)',
              background: mosaic ? 'var(--color-secondary-container)' : 'transparent',
              color: mosaic ? 'var(--color-on-secondary-container)' : 'var(--color-on-surface-variant)',
              cursor: 'pointer',
            }}
          >
            <MosaicIcon />
          </button>
        )}
        {activeIdentity && !mosaic && (
          <button
            type="button"
            onClick={() => basculerVideo(activeIdentity)}
            title={videoMasquee
              ? t("screenShare.showVideo")
              : t("screenShare.hideVideo")}
            aria-label={videoMasquee
              ? t("screenShare.showVideo")
              : t("screenShare.hideVideo")}
            aria-pressed={videoMasquee}
            className="flex items-center transition-colors shrink-0"
            style={{
              marginLeft: activeShares.length > 1 ? 0 : 'auto',
              padding: '0 10px', alignSelf: 'stretch',
              border: 'none', borderLeft: '1px solid var(--color-outline-variant)',
              background: videoMasquee ? 'var(--color-secondary-container)' : 'transparent',
              color: videoMasquee ? 'var(--color-on-secondary-container)' : 'var(--color-on-surface-variant)',
              cursor: 'pointer',
            }}
          >
            {videoMasquee ? <EyeOffIcon /> : <EyeIcon />}
          </button>
        )}
        {!isMobile && <button
          type="button"
          onClick={toggleShareDock}
          title={t("screenShare.floatView")}
          aria-label={t("screenShare.floatView")}
          className="flex items-center transition-colors shrink-0"
          style={{
            marginLeft: activeShares.length > 1 || (activeIdentity && !mosaic) ? 0 : 'auto',
            padding: '0 10px', alignSelf: 'stretch',
            border: 'none', borderLeft: '1px solid var(--color-outline-variant)',
            background: 'transparent', color: 'var(--color-on-surface-variant)',
            cursor: 'pointer',
          }}
        >
          <FloatIcon />
        </button>}
        {activeIdentity && !mosaic && shareDock !== "floating" && (
          <button
            type="button"
            onClick={handleToggleFullscreen}
            title={t("chat.fullscreen")}
            aria-label={t("chat.fullscreen")}
            className="flex items-center transition-colors shrink-0"
            style={{
              padding: '0 10px', alignSelf: 'stretch',
              border: 'none', borderLeft: '1px solid var(--color-outline-variant)',
              background: 'transparent', color: 'var(--color-on-surface-variant)',
              cursor: 'pointer',
            }}
          >
            <ExpandIcon />
          </button>
        )}
      </div>
      {mosaic && mosaicShares.length > 0 ? (
        /* Mosaic view: one tile per share, each paints its own frames (see
           ShareTile). Click on a tile = single view. */
        <div style={{
          width: '100%',
          maxHeight: `${shareViewMaxVh}vh`,
          overflowY: 'auto',
          padding: 8,
          display: 'grid',
          gridTemplateColumns: 'repeat(auto-fit, minmax(280px, 1fr))',
          gap: 8,
          background: LETTERBOX_BLACK,
        }}>
          {mosaicShares.map((s) => {
            const tileActive = s.participantIdentity === activeIdentity;
            const tileMuted = tileActive ? audioMuted : screenShareAudioState(s.participantIdentity).muted;
            return (
              <ShareTile
                key={s.participantIdentity}
                identity={s.participantIdentity}
                name={s.participantName}
                hasAudio={!!s.hasAudio}
                muted={tileMuted}
                volume={screenShareAudioState(s.participantIdentity).volume}
                subscribe={(cb) => subscribeFrames(s.participantIdentity, cb)}
                getLatest={() => framesRef.current.get(s.participantIdentity)}
                onSelect={() => {
                  // With the floating card: clicking a tile SWAPS the share of
                  // the card (the mosaic stays); without a card, back to the
                  // single view of this share.
                  setSelectedId(s.participantIdentity);
                  if (shareDock !== "floating") setMosaic(false);
                }}
                onToggleMute={handleToggleAudioMute}
                onVolumeChange={handleVolumeChange}
                markPointed={(id) => { pointedTargetsRef.current.add(id); }}
              />
            );
          })}
        </div>
      ) : (
      <div ref={containerRef} className="screen-share-viewer" style={{ position: 'relative', width: '100%', maxHeight: `${shareViewMaxVh}vh`, display: 'flex', justifyContent: 'center' }}>
        <canvas
          ref={canvasRef}
          aria-label={activeShare.participantName}
          className="w-full object-contain"
          style={{
            background: 'black',
            touchAction: 'none',
            maxHeight: `${shareViewMaxVh}vh`,
            display: partageDetache || videoMasquee ? 'none' : 'block',
            // Read by `applyNativeFrameSize` to limit the width to "maximum
            // height × ratio of the stream": the box then fits the picture
            // instead of letting it float between inert black bands.
            ['--sion-share-max-height' as string]: `${shareViewMaxVh}vh`,
          } as React.CSSProperties}
        />
        {partageDetache && <button type="button" className="sion-meeting-detached" onClick={closeVideoMeeting}>{t("meeting.detached")}</button>}
        {videoMasquee && activeIdentity && (
          <div style={{
            width: '100%', padding: '14px 16px', display: 'flex', alignItems: 'center', gap: 12,
            background: 'var(--color-surface-container)', color: 'var(--color-on-surface-variant)', fontSize: 13,
          }}>
            <EyeOffIcon />
            <span style={{ flex: 1, minWidth: 0 }}>
              {t("screenShare.videoHidden")}
            </span>
            <button
              type="button"
              onClick={() => basculerVideo(activeIdentity)}
              style={{
                padding: '6px 12px', borderRadius: 999, border: 'none', cursor: 'pointer',
                background: 'var(--color-primary)', color: 'var(--color-on-primary)', fontSize: 12, fontWeight: 600,
              }}
            >
              {t("screenShare.showVideo")}
            </button>
          </div>
        )}
        {/* Carousel chevrons — overlaid on the video edges, in addition to the
            top tab bar, for quick prev/next cycling. Only when >1 share. */}
        {activeShares.length > 1 && (
          <>
            <button
              type="button"
              onClick={() => goToShare(-1)}
              title={t("screenShare.prevShare")}
              aria-label={t("screenShare.prevShare")}
              className="absolute left-2 top-1/2 flex items-center justify-center rounded-full transition-colors hover:!bg-black/75"
              style={{ width: 38, height: 38, transform: 'translateY(-50%)', background: 'rgba(0,0,0,0.5)', color: 'white', zIndex: 200 }}
            >
              <ChevronLeftIcon />
            </button>
            <button
              type="button"
              onClick={() => goToShare(1)}
              title={t("screenShare.nextShare")}
              aria-label={t("screenShare.nextShare")}
              className="absolute right-2 top-1/2 flex items-center justify-center rounded-full transition-colors hover:!bg-black/75"
              style={{ width: 38, height: 38, transform: 'translateY(-50%)', background: 'rgba(0,0,0,0.5)', color: 'white', zIndex: 200 }}
            >
              <ChevronRightIcon />
            </button>
            <div
              className="absolute top-2 left-1/2 text-xs px-2 py-0.5 rounded-full"
              style={{ transform: 'translateX(-50%)', background: 'rgba(0,0,0,0.5)', color: 'white', zIndex: 200 }}
            >
              {activeIndex + 1}/{activeShares.length}
            </div>
          </>
        )}
        {/* Click ripples. Positioned against the video *content* rect (not
            the element rect) so ripples land on the sharer's actual pixels
            when the video is letterboxed. */}
        <div style={{
          position: 'absolute',
          left: contentBox?.left ?? 0,
          top: contentBox?.top ?? 0,
          width: contentBox?.width ?? '100%',
          height: contentBox?.height ?? '100%',
          pointerEvents: 'none',
          overflow: 'hidden',
        }}>
          {visibleClicks.map((c, idx) => (
            <div key={c.id} style={{ position: 'absolute', left: `${c.x * 100}%`, top: `${c.y * 100}%` }}>
              {[0, 120, 240].map((delay) => (
                <div key={delay} style={{
                  position: 'absolute',
                  left: 0, top: 0,
                  width: 28, height: 28,
                  borderRadius: '50%',
                  border: `2.5px solid ${colorForIdentity(c.identity)}`,
                  boxSizing: 'border-box',
                  animation: `sion-ripple-viewer 600ms ${delay}ms cubic-bezier(0.2, 0.6, 0.2, 1) forwards`,
                  opacity: 0,
                  zIndex: 100 + idx,
                  pointerEvents: 'none',
                }} />
              ))}
            </div>
          ))}
        </div>
        {/* Cursor overlay. Positioned against the video content rect (sized
            via contentBox) so percent-based placement stays aligned with the
            sharer's screen pixels when the video is letterboxed.
            pointer-events: none so overlays never steal the video controls.
            Children handled straight in the DOM (`syncCursorLayer`), not in React. */}
        <div ref={cursorLayerRef} style={{
          position: 'absolute',
          left: contentBox?.left ?? 0,
          top: contentBox?.top ?? 0,
          width: contentBox?.width ?? '100%',
          height: contentBox?.height ?? '100%',
          pointerEvents: 'none',
          overflow: 'hidden',
        }}>
        </div>
        {/* Full screen button over the video (its visibility comes from the
            `.ss-expand` rule of the <style> above: on hover, with the keyboard
            and on touch screens). The double click on the video stays
            equivalent. */}
        {!partageDetache && !videoMasquee && <button
          type="button"
          onClick={handleToggleFullscreen}
          title={t("chat.fullscreen")}
          aria-label={t("chat.fullscreen")}
          className="ss-expand absolute flex items-center justify-center rounded-full"
          style={{
            right: 10, bottom: 10, width: 38, height: 38, padding: 0,
            background: 'rgba(0,0,0,0.5)', color: 'white', zIndex: 200,
            border: 'none', cursor: 'pointer',
          }}
        >
          <ExpandIcon />
        </button>}
      </div>
      )}
      {/* Height handle of the share: drag up to shrink (the chat gets more
          room), down to enlarge; double click = 50 %. The value is kept with
          the layout (restored at loading). */}
      {!partageDetache && <ResizeHandle
        side="bottom"
        value={(shareViewMaxVh / 100) * (window.innerHeight || 800)}
        min={(SHARE_VIEW_MIN_VH / 100) * (window.innerHeight || 800)}
        max={(SHARE_VIEW_MAX_VH / 100) * (window.innerHeight || 800)}
        onChange={(px) => setShareViewMaxVh((px / (window.innerHeight || 800)) * 100)}
        onReset={resetShareViewMaxVh}
        label={t("layout.resizeShareView")}
      />}
      {/* Mosaic + floating card: they add up (the card is `position: fixed`,
          out of the flow, with no effect on the grid). */}
    </div>
  );
}
