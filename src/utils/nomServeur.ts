/** Label of the connected server, used in the navigation and the rooms. */
export function nomServeur(url?: string): string {
  if (!url) return "Sion";
  try { return new URL(url).hostname; }
  catch { return url; }
}
