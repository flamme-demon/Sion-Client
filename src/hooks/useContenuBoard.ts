import { useEffect, useRef, useState } from "react";
import { surMessages } from "../services/matrixCore";

/**
 * Content of a board (sounds or memes), read again when its room changes.
 *
 * Only that room counts, and its messages are grouped: otherwise a busy room
 * would restart the reading at each message.
 */
export function useContenuBoard<T>(trouverSalon: () => Promise<string | null>, lister: () => Promise<T[]>, etiquette: string) {
  const [elements, setElements] = useState<T[]>([]);
  const [salon, setSalon] = useState<string | null>(null);
  const relire = useRef<() => void>(() => {});
  const source = useRef({ trouverSalon, lister, etiquette });

  useEffect(() => {
    const { trouverSalon, lister, etiquette } = source.current;
    let ferme = false;
    let minuterie: ReturnType<typeof setTimeout> | undefined;
    let suivi: string | null = null;
    let enCours = false;
    let demande = false;
    const rafraichir = async () => {
      if (ferme) return;
      if (enCours) { demande = true; return; }
      enCours = true;
      try {
        suivi = await trouverSalon();
        if (ferme) return;
        setSalon(suivi);
        const liste = await lister();
        if (!ferme) setElements(liste);
      } catch (err) {
        if (!ferme) console.warn(`[Sion][${etiquette}] rafraîchissement impossible`, err);
      } finally {
        enCours = false;
        if (demande && !ferme) { demande = false; void rafraichir(); }
      }
    };
    relire.current = () => { void rafraichir(); };
    void rafraichir();
    let arreter: (() => void) | undefined;
    surMessages((fil) => {
      if (!suivi || fil.salon !== suivi) return;
      clearTimeout(minuterie);
      minuterie = setTimeout(() => { void rafraichir(); }, 200);
    }).then(
      (stop) => { if (ferme) stop(); else arreter = stop; },
      (err) => console.warn(`[Sion][${etiquette}] suivi impossible`, err),
    );
    return () => {
      ferme = true;
      clearTimeout(minuterie);
      arreter?.();
    };
  }, []);

  // The room may not be known yet (panel opened before the first sync).
  useEffect(() => {
    if (salon) return;
    const id = setInterval(() => relire.current(), 2000);
    return () => clearInterval(id);
  }, [salon]);

  return { elements, salon, relire };
}
