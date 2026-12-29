/**
 * Displayed time of a message ("14:05"). A single formatter for the whole app:
 * `toLocaleTimeString` with options creates one at each call, and the core
 * publishes whole threads again at each change.
 */
const FORMAT_HEURE = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit" });

export function heureMessage(ts: number): string {
  return FORMAT_HEURE.format(new Date(ts));
}
