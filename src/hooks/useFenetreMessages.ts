import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type { ChatMessage } from "../types/matrix";

const PAGE = 60;
const id = (message: ChatMessage) => message.eventId || String(message.id);

/**
 * Coming back to a room does not mount its whole history in the DOM. The pages
 * already in memory appear when going up, before any network pagination.
 */
export function useFenetreMessages(salon: string, messages: readonly ChatMessage[], cible: number,
  container: () => HTMLDivElement | null) {
  const initial = Math.max(0, Math.min(messages.length - PAGE, cible >= 0 ? cible - 1 : messages.length));
  const [fenetre, setFenetre] = useState({ salon, premier: messages[initial] ? id(messages[initial]) : null, depuisDebut: initial === 0 });
  const courant = fenetre.salon === salon && fenetre.premier ? messages.findIndex(m => id(m) === fenetre.premier) : -1;
  const debut = courant >= 0 ? fenetre.depuisDebut ? 0 : Math.min(courant, cible >= 0 ? Math.max(0, cible - 1) : courant) : initial;
  // Keep an identity rather than a number: a new message or a page received at the
  // top must not shift the view someone is reading.
  const premier = messages[debut] ? id(messages[debut]) : null;
  if (fenetre.salon !== salon || fenetre.premier !== premier) setFenetre({ salon, premier, depuisDebut: debut === 0 });
  const ancre = useRef<{ salon: string; hauteur: number; haut: number } | null>(null);
  const afficherPlus = useCallback(() => {
    const el = container();
    if (!el || debut === 0) return;
    ancre.current = { salon, hauteur: el.scrollHeight, haut: el.scrollTop };
    const prochainIndex = Math.max(0, debut - PAGE);
    setFenetre({ salon, premier: id(messages[prochainIndex]), depuisDebut: prochainIndex === 0 });
  }, [salon, messages, debut, container]);
  useLayoutEffect(() => {
    const avant = ancre.current;
    ancre.current = null;
    const el = container();
    if (avant?.salon === salon && el) el.scrollTop = avant.haut + el.scrollHeight - avant.hauteur;
  }, [salon, debut, container]);
  return { debut, afficherPlus };
}
