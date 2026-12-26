import type { ChatMessage } from "../types/matrix";

/**
 * A complete thread may arrive before the HTTP acknowledgement, or between two
 * sendings. Only the echoes still missing from the thread are kept; never
 * compared by text, since two identical messages may be sent in a row.
 */
export function fusionnerEchos(avant: ChatMessage[], fil: ChatMessage[]): ChatMessage[] {
  const ids = new Set(fil.map((m) => m.eventId ?? m.id));
  const transactions = new Set(fil.filter((m) => m.transactionId).map((m) => `${m.senderId}/${m.transactionId}`));
  const echos = avant.filter((m) => m.localEcho
    && !ids.has(m.eventId ?? m.id)
    && !(m.transactionId && transactions.has(`${m.senderId}/${m.transactionId}`)));
  return echos.length ? [...fil, ...echos] : fil;
}

/**
 * The acknowledgement gives a real ID: the message stays visible without
 * waiting for the synchronisation. If that has already replaced it, its server
 * content is kept.
 */
export function confirmerEcho(messages: ChatMessage[], transaction: string, eventId: string): ChatMessage[] {
  const echo = messages.find((m) => m.localEcho && m.transactionId === transaction);
  if (!echo) return messages;
  if (messages.some((m) => !m.localEcho && m.eventId === eventId)) {
    return messages.filter((m) => m !== echo);
  }
  return messages.map((m) => m === echo ? { ...m, id: eventId, eventId, sending: false } : m);
}
