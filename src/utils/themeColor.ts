/**
 * Resolution of the theme colours for the uses that do not accept `var()`,
 * typically the 2D canvases (`ctx.fillStyle`), which need a concrete colour.
 * The fallback keeps the rendering right when the token is missing (test).
 */
export function themeColor(name: string, fallback: string): string {
  const v = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  return v || fallback;
}
