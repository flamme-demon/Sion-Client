import { useEffect, useState } from "react";
import { etatConnexion, pageCompte } from "../services/matrixCore";
import { openExternalUrl } from "../utils/openExternal";

async function ouvrir(...demande: Parameters<typeof pageCompte>): Promise<void> {
  const url = await pageCompte(...demande);
  if (!url) throw new Error("ce serveur n'annonce pas de page de compte");
  openExternalUrl(url);
}

/**
 * An account opened on the page of its server has no password in Sion: its
 * settings open in the browser through the returned function. `null` for an
 * account with a password.
 */
export function usePageCompte(): typeof ouvrir | null {
  const [parPage, setParPage] = useState(false);
  useEffect(() => {
    let demonte = false;
    void etatConnexion().then((e) => { if (!demonte) setParPage(e.etat === "connecte" && e.navigateur); }).catch(() => {});
    return () => { demonte = true; };
  }, []);
  return parPage ? ouvrir : null;
}
