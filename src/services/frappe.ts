/**
 * "Typing": what the text field tells the server.
 *
 * One call per keystroke would be useless: "typing" is only repeated every 3 s
 * at most (the server keeps the indication ~4 s longer, and matrix-sdk filters
 * again behind), and "done" is sent after 5 s without a keystroke, when
 * sending, when emptying the field or when changing room.
 */

const RAPPEL_MS = 3_000;
const SILENCE_MS = 5_000;

let salonEnCours: string | null = null;
let dernierRappel = 0;
let minuterie: ReturnType<typeof setTimeout> | null = null;

async function envoyer(salon: string, actif: boolean): Promise<void> {
  const core = await import("./matrixCore");
  await core.ecrire(salon, actif).catch(() => {});
}

/** A keystroke in the field of the room. */
export function jEcris(salon: string): void {
  if (!salon) return;
  if (salonEnCours && salonEnCours !== salon) jArrete();
  const maintenant = Date.now();
  if (salonEnCours !== salon || maintenant - dernierRappel >= RAPPEL_MS) {
    salonEnCours = salon;
    dernierRappel = maintenant;
    void envoyer(salon, true);
  }
  if (minuterie) clearTimeout(minuterie);
  minuterie = setTimeout(jArrete, SILENCE_MS);
}

/** End of typing: message sent, field emptied, room left, silence. */
export function jArrete(): void {
  if (minuterie) {
    clearTimeout(minuterie);
    minuterie = null;
  }
  const salon = salonEnCours;
  salonEnCours = null;
  dernierRappel = 0;
  if (salon) void envoyer(salon, false);
}
