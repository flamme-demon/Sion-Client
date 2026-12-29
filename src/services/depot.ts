
/**
 * Bytes per sending on Android: small enough not to hold a whole video as
 * base64 in the WebView.
 */
export const MORCEAU = 3 * 1024 * 1024;

/** Content of a file in base64, the only format Tauri passes on Android. */
export const enBase64 = (morceau: Blob) => new Promise<string>((ok, refus) => {
  const lecteur = new FileReader();
  lecteur.onload = () => { const url = String(lecteur.result); ok(url.slice(url.indexOf(",") + 1)); };
  lecteur.onerror = () => refus(lecteur.error ?? new Error("lecture du fichier impossible"));
  lecteur.readAsDataURL(morceau);
});

/**
 * Stages a file for a command that reads it in Rust; returns its path. Raw
 * bytes, except on Android: Tauri passes no binary body there, so the file goes
 * through as base64 pieces, in order.
 */
export async function deposer(fichier: File): Promise<string> {
  const { invoke } = await import("@tauri-apps/api/core");
  const headers = { "x-sion-ext": (fichier.name.split(".").pop() || "bin").toLowerCase() };
  let chemin: string | null = null;
  let debut = 0;
  do {
    const base64 = await enBase64(fichier.slice(debut, debut + MORCEAU));
    chemin = await invoke<string>("stage_media", { base64, suite: chemin }, { headers });
    debut += MORCEAU;
  } while (debut < fichier.size);
  return chemin;
}
