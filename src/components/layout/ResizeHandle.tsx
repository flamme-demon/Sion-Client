import { useCallback, useEffect, useRef } from "react";

/**
 * Resize handle of a panel (shared part: sidebar, right dock, screen share
 * area).
 *
 * - Pointer drag with capture: the events keep arriving even above a
 *   neighbouring canvas/video (screen share).
 * - Keyboard: `role="separator"` + arrows (8 px steps), Home/End for the
 *   limits, double click to reset.
 * - During the drag, `body.layout-resizing` disables text selection, sets the
 *   global cursor and neutralises `pointer-events` on canvas/video, which may
 *   otherwise swallow the pointermove events.
 * - `side` is the EDGE of the panel that carries the handle and gives the axis:
 *   `left`/`right` = vertical handle (widths); `top`/`bottom` = horizontal
 *   handle (heights). Dragging away from the panel enlarges it.
 */
export interface ResizeHandleProps {
  /**
   * Edge of the panel: "right" (grows when dragged to the right), "left" (to
   * the left), "bottom" (down), "top" (up).
   */
  side: "left" | "right" | "top" | "bottom";
  /** Current size of the panel: shown in aria, default anchor of the drag. */
  value: number;
  /**
   * Explicit drag anchor (default: `value`). The sidebar uses it to anchor a
   * drag started from the rail at the unfolding threshold: otherwise, leaving
   * the rail would take ~120 px of movement before the first pixel of growth.
   */
  startValue?: number;
  min: number;
  max: number;
  /** Requested size (may leave [min, max]: the store decides). */
  onChange: (size: number) => void;
  onReset: () => void;
  /** Accessible label + tooltip. */
  label: string;
  /** Step of the keyboard arrows, in px. */
  step?: number;
}

const DRAG_CLASS = "layout-resizing";

export function ResizeHandle({
  side,
  value,
  startValue,
  min,
  max,
  onChange,
  onReset,
  label,
  step = 8,
}: ResizeHandleProps) {
  const horizontal = side === "top" || side === "bottom";
  // A handle on the right/bottom edge grows when dragged down/to the right.
  const growsOutward = side === "right" || side === "bottom";
  const dragRef = useRef<{ pointerId: number; start: number; base: number } | null>(null);

  const endDrag = useCallback(() => {
    dragRef.current = null;
    document.body.classList.remove(DRAG_CLASS);
  }, []);

  // Safety net: unmounted in the middle of a drag (change of view, hot reload),
  // the body class must not stay stuck.
  useEffect(() => {
    return () => document.body.classList.remove(DRAG_CLASS);
  }, []);

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = {
      pointerId: e.pointerId,
      start: horizontal ? e.clientY : e.clientX,
      base: startValue ?? value,
    };
    document.body.classList.add(DRAG_CLASS);
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag || drag.pointerId !== e.pointerId) return;
    const delta = (horizontal ? e.clientY : e.clientX) - drag.start;
    onChange(drag.base + (growsOutward ? delta : -delta));
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (dragRef.current?.pointerId !== e.pointerId) return;
    if (e.currentTarget.hasPointerCapture?.(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    endDrag();
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const growKey = side === "right" ? "ArrowRight" : side === "left" ? "ArrowLeft" : side === "bottom" ? "ArrowDown" : "ArrowUp";
    const shrinkKey = side === "right" ? "ArrowLeft" : side === "left" ? "ArrowRight" : side === "bottom" ? "ArrowUp" : "ArrowDown";
    // In rail mode, `startValue` carries the unfolding anchor: the arrows must
    // start from there for the expansion to work with the keyboard too.
    const base = startValue ?? value;
    if (e.key === growKey) {
      e.preventDefault();
      onChange(base + step);
    } else if (e.key === shrinkKey) {
      e.preventDefault();
      onChange(base - step);
    } else if (e.key === "Home") {
      e.preventDefault();
      onChange(min);
    } else if (e.key === "End") {
      e.preventDefault();
      onChange(max);
    }
  };

  return (
    <div
      className={`panel-resize-handle${horizontal ? " panel-resize-handle--horizontal" : ""}`}
      role="separator"
      aria-orientation={horizontal ? "horizontal" : "vertical"}
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={Math.round(value)}
      tabIndex={0}
      title={label}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onPointerCancel={endDrag}
      onLostPointerCapture={endDrag}
      onDoubleClick={onReset}
      onKeyDown={handleKeyDown}
    />
  );
}
