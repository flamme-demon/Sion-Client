/**
 * Order in which the cameras are tried to scan a QR code: the rear ones first,
 * the main one at the top.
 *
 * With "rear camera" alone, Chromium may open an auxiliary one that delivers no
 * picture: frozen preview, nothing to scan. On Android, Chromium names the
 * cameras "camera2 <number>, facing back|front"; the main one is usually the
 * smallest number.
 */
export function ordreCameras(cameras: readonly { deviceId: string; label: string }[]): string[] {
  const numero = (libelle: string) => {
    const n = /camera\d?\s+(\d+)/i.exec(libelle)?.[1];
    return n === undefined ? Number.MAX_SAFE_INTEGER : Number(n);
  };
  const arriere = (libelle: string) => (/back|rear|environment|arrière/i.test(libelle) ? 0 : 1);
  return [...cameras]
    .sort((a, b) => arriere(a.label) - arriere(b.label) || numero(a.label) - numero(b.label))
    .map((c) => c.deviceId);
}
