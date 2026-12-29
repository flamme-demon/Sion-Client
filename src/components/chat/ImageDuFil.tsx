// Picture of the thread, unloaded when it leaves the screen.
//
// A picture stays decoded in memory as long as its `<img>` is mounted, wherever
// it is in the scrolling. Measured: after scrolling up a whole history, 349
// pictures took 264 MB, about 0.9 MB each, the size of a decoded thumbnail.
//
// The picture is therefore only mounted when it comes close to the view, and
// unmounted when it moves away. Its place stays reserved, so the thread does
// not jump, and the cache of the engine makes the return immediate.
import { useEffect, useRef, useState, type CSSProperties } from "react";

interface Props {
  src: string | null | undefined;
  alt: string;
  style?: CSSProperties;
  onClick?: () => void;
  onError?: () => void;
  title?: string;
  onContextMenu?: (e: React.MouseEvent) => void;
  className?: string;
}

/**
 * Margin around the view where the picture stays mounted.
 *
 * Wide enough for normal scrolling to never show an empty place, narrow enough
 * for a climb of several hundred messages to keep only a handful in memory.
 */
const MARGE = "600px";

export function ImageDuFil({ src, alt, style, onClick, onError, title, onContextMenu, className }: Props) {
  const boiteRef = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const el = boiteRef.current;
    if (!el) return;
    if (typeof IntersectionObserver === "undefined") {
      // No observer: show everything. Deferred by one frame so that no state is
      // set during the effect itself.
      const t = requestAnimationFrame(() => setVisible(true));
      return () => cancelAnimationFrame(t);
    }
    // The observer stays active: unlike the usual lazy loading, it must also
    // tell when the picture MOVES AWAY.
    const io = new IntersectionObserver(
      (entrees) => setVisible(entrees.some((e) => e.isIntersecting)),
      { rootMargin: MARGE },
    );
    io.observe(el);
    return () => io.disconnect();
  }, []);

  return (
    <div ref={boiteRef} className={className} style={{ ...style, overflow: 'hidden' }} onClick={onClick} onContextMenu={onContextMenu} title={title}
      role={onClick ? "button" : undefined} tabIndex={onClick ? 0 : undefined} aria-label={onClick ? alt : undefined}
      onKeyDown={onClick ? (event) => { if (event.key === "Enter" || event.key === " ") { event.preventDefault(); event.stopPropagation(); onClick(); } } : undefined}>
      {visible && src ? (
        <img
          src={src}
          alt={alt}
          onError={onError}
          style={{ width: '100%', height: '100%', objectFit: 'cover', display: 'block' }}
        />
      ) : (
        // Neutral background in place of the picture: the box keeps its
        // dimensions, so the scrolling does not move when unloading.
        <div style={{ width: '100%', height: '100%', background: 'var(--color-surface-container-high)' }} />
      )}
    </div>
  );
}
