import { SUR_ANDROID } from "../utils/plateforme";

/** Octets par envoi sous Android : assez petit pour ne pas tenir une vidéo
 *  entière en base64 dans la WebView. */
export const MORCEAU = 3 * 1024 * 1024;

/** Contenu d'un fichier en base64, seul format que Tauri transmet sous Android. */
export const enBase64 = (morceau: Blob) => new Promise<string>((ok, refus) => {
  const lecteur = new FileReader();
  lecteur.onload = () => { const url = String(lecteur.result); ok(url.slice(url.indexOf(",") + 1)); };
  lecteur.onerror = () => refus(lecteur.error ?? new Error("lecture du fichier impossible"));
  lecteur.readAsDataURL(morceau);
});

/** Dépose un fichier pour une commande qui le lit en Rust ; rend son chemin.
 *  Octets bruts, sauf sous Android : Tauri n'y transmet pas de corps binaire,
 *  le fichier passe donc en morceaux base64, dans l'ordre. */
export async function deposer(fichier: File): Promise<string> {
  const { invoke } = await import("@tauri-apps/api/core");
  const headers = { "x-sion-ext": (fichier.name.split(".").pop() || "bin").toLowerCase() };
  if (!SUR_ANDROID) return invoke<string>("stage_media", new Uint8Array(await fichier.arrayBuffer()), { headers });
  let chemin: string | null = null;
  let debut = 0;
  do {
    const base64 = await enBase64(fichier.slice(debut, debut + MORCEAU));
    chemin = await invoke<string>("stage_media", { base64, suite: chemin }, { headers });
    debut += MORCEAU;
  } while (debut < fichier.size);
  return chemin;
}
