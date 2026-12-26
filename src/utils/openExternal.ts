import { invoke } from "@tauri-apps/api/core";

/** Opens a link with the phone's default application, through the Kotlin bridge. */
export function openExternalUrl(url: string): void {
  const bridge = (window as unknown as { __SION__?: { openUrl?: (u: string) => boolean } }).__SION__;
  if (!bridge?.openUrl?.(url)) console.warn("[Sion] no application for this link:", url);
}

/** Opens an attachment (media URL) or a saved download (content URI) with its default application. */
export async function openFile(source: string, filename: string): Promise<void> {
  try {
    await invoke("open_file", { source, filename });
  } catch (err) {
    console.warn("[Sion] open_file failed:", err);
  }
}

/** Saves an attachment to the phone's Downloads folder; returns its content URI. */
export async function downloadFileToDownloads(url: string, filename: string): Promise<string | null> {
  try {
    return await invoke<string>("download_file", { url, filename });
  } catch (err) {
    console.warn("[Sion] download_file failed:", err);
    return null;
  }
}
