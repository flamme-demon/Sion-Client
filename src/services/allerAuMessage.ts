/**
 * "Go to the message" (pinned messages, quote of a reply).
 *
 * Already in the loaded thread: scroll to it. Otherwise it is shown in full in
 * a window: the core only keeps the last 300 messages of a room, so an older
 * pinned message could not be reached.
 */
import { useAppStore } from "../stores/useAppStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { useLayoutStore } from "../stores/useLayoutStore";

export function allerAuMessage(eventId: string): void {
  const app = useAppStore.getState();
  const salon = app.activeChannel;
  const charges = salon ? useMatrixStore.getState().messages[salon] ?? [] : [];
  const present = charges.some((m) => (m.eventId || String(m.id)) === eventId);
  if (present) app.setScrollToMessageId(eventId);
  else app.setApercuMessage(eventId);
  // Phone: the sheet of the pinned messages covers the thread, so it is closed
  // to show the message.
  if (typeof window !== "undefined" && window.innerWidth < 768) {
    useLayoutStore.getState().fermerPanneau();
  }
}
