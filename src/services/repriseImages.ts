/**
 * Retry of the pictures served by the core.
 *
 * A web engine may fail to reuse a `sion-media://` picture already loaded in
 * the page: a second `<img>` with the same address fails at once, WITHOUT
 * asking the core again. Yet the same addresses come back everywhere: an avatar
 * at each message, a picture of the thread unmounted then mounted again while
 * scrolling (`ImageDuFil`), everything after a reconnection.
 *
 * A picture of the core that fails is therefore loaded ONCE more under a unique
 * address (the core ignores the added parameter and serves from its cache); if
 * the retry fails too, the error follows its normal course (`onError` of the
 * component).
 */
const PREFIXES = ["sion-media://", "http://sion-media.localhost/"];
const MARQUE = "reprise";

let installee = false;
let compteur = 0;
// Unique from one loading of the page to the next as well: the engine remembers
// the addresses from before a reload, and a counter starting from 1 again would
// fall on one of them.
const PAGE = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;

/**
 * Retry address, unique, or `null` when the picture is not from the core or was
 * already retried. Also for a detached picture (`new Image()`), whose error
 * does not go through `window`.
 */
export function adresseDeReprise(src: string): string | null {
  if (!PREFIXES.some((p) => src.startsWith(p))) return null;
  let url: URL;
  try {
    url = new URL(src);
  } catch {
    return null;
  }
  if (url.searchParams.has(MARQUE)) return null;
  url.searchParams.set(MARQUE, `${PAGE}-${++compteur}`);
  return url.toString();
}

export function installerRepriseImages(): void {
  if (installee) return;
  installee = true;
  // Capture phase on `window`: runs before the `onError` of the component,
  // which is stopped during the retry (otherwise a thumbnail would needlessly
  // fall back to the original, an avatar to its initials…).
  window.addEventListener(
    "error",
    (e) => {
      const img = e.target;
      if (!(img instanceof HTMLImageElement)) return;
      const reprise = adresseDeReprise(img.getAttribute("src") ?? "");
      if (!reprise) return;
      e.stopImmediatePropagation();
      img.src = reprise;
    },
    true,
  );
}
