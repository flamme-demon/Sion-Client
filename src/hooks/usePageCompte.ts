import { useEffect, useState } from "react";
import { etatConnexion, pageCompte } from "../services/matrixCore";
import { moteurRust } from "../services/moteur";
import { openExternalUrl } from "../utils/openExternal";

async function ouvrir(...demande: Parameters<typeof pageCompte>): Promise<void> {
  const url = await pageCompte(...demande);
  if (!url) throw new Error("ce serveur n'annonce pas de page de compte");
  await openExternalUrl(url);
}

/** Un compte ouvert sur la page de son serveur n'a pas de mot de passe dans
 *  Sion : ses réglages s'ouvrent dans le navigateur par la fonction rendue.
 *  `null` pour un compte à mot de passe. */
export function usePageCompte(): typeof ouvrir | null {
  const [parPage, setParPage] = useState(false);
  useEffect(() => {
    if (!moteurRust()) return;
    let demonte = false;
    void etatConnexion().then((e) => { if (!demonte) setParPage(e.etat === "connecte" && e.navigateur); }).catch(() => {});
    return () => { demonte = true; };
  }, []);
  return parPage ? ouvrir : null;
}
