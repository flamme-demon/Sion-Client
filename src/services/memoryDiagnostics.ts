/**
 * Memory diagnostics, DEV only.
 *
 * Goal: compare the RSS curve of the web process (measured by the system, it
 * never goes down) with what the app **really holds** on the JS side, to tell a
 * leak from a ceiling that stays high.
 *
 * Two measures, every 30 s, in the console (so in the log file of the app):
 * - messages held: total, number of rooms, largest room;
 * - object URLs (`blob:`): created, revoked, alive. A gap that keeps growing
 *   means blobs held (media, panel backgrounds…).
 *
 * No cost in production: the module returns at once when `!DEV`.
 */
export function installMemoryDiagnostics(): void {
  if (!import.meta.env.DEV) return;

  // 0. Freezes of the main thread: a 50 ms timer measures its own delay. Everything that keeps the
  //    thread busy (render, heavy processing) pushes it back by as much, which is what the user
  //    feels as a freeze.
  const PAS_MS = 50;
  let attendu = performance.now() + PAS_MS;
  let gelMax = 0;
  let gels100 = 0;
  let gels250 = 0;
  let bloqueMs = 0;
  let pasMasques = 0;
  setInterval(() => {
    const maintenant = performance.now();
    const retard = maintenant - attendu;
    // Hidden page: the timers are limited to 1 Hz, so the measured delay would
    // be this limit and not a freeze.
    if (document.hidden) {
      pasMasques += 1;
    } else if (retard > 0) {
      gelMax = Math.max(gelMax, retard);
      if (retard > 100) gels100 += 1;
      if (retard > 250) gels250 += 1;
      if (retard > 16) bloqueMs += retard;
    }
    attendu = maintenant + PAS_MS;
  }, PAS_MS);
  const resumeGels = () => {
    const r = `gel(max=${Math.round(gelMax)} ms, >100 ms=${gels100}, >250 ms=${gels250}, bloqué=${Math.round(bloqueMs)} ms/30 s${pasMasques ? `, page masquée ${pasMasques} pas` : ""})`;
    pasMasques = 0;
    gelMax = 0;
    gels100 = 0;
    gels250 = 0;
    bloqueMs = 0;
    return r;
  };

  // 1. Compteurs d'object URLs.
  let created = 0;
  let revoked = 0;
  const realCreate = URL.createObjectURL.bind(URL);
  const realRevoke = URL.revokeObjectURL.bind(URL);
  URL.createObjectURL = (obj: Blob | MediaSource) => {
    created += 1;
    return realCreate(obj);
  };
  URL.revokeObjectURL = (url: string) => {
    revoked += 1;
    return realRevoke(url);
  };

  // 2. Periodic sample.
  setInterval(() => {
    void import("../stores/useMatrixStore").then(async ({ useMatrixStore }) => {
      // These diagnostics keep the main thread busy themselves (walking the
      // DOM, serialising the messages): timed, to subtract them from the
      // freezes.
      const debutDiag = performance.now();
      const messages = useMatrixStore.getState().messages;
      let total = 0;
      let rooms = 0;
      let biggest = 0;
      for (const list of Object.values(messages)) {
        total += list.length;
        rooms += 1;
        biggest = Math.max(biggest, list.length);
      }
      // The log plugin writes to the log FILE of the app; console.info stays
      // for the DevTools console of the webview. Structural probes: a forgotten
      // canvas (or a leak of DOM nodes) is the usual suspect for gigabytes, a
      // 1080p canvas being 8 MB.
      const canvases = Array.from(document.querySelectorAll("canvas"));
      const canvasMb = Math.round(
        canvases.reduce((sum, c) => sum + c.width * c.height * 4, 0) / (1024 * 1024),
      );
      const nodes = document.getElementsByTagName("*").length;
      // Voice participants: the app receives updates several times per second
      // in a voice room, a prime suspect for steady growth without messages.
      let voice = "?";
      try {
        const { useLiveKitStore } = await import("../stores/useLiveKitStore");
        const p = useLiveKitStore.getState().participants;
        voice = `${p.length} (parlent=${p.filter((x) => x.isSpeaking).length})`;
      } catch { /* store not ready */ }
      // DECODED pictures: the heaviest and least visible item.
      //
      // A 200 kB file takes its surface in memory once decoded, four bytes per
      // pixel. The node counter does not show it, nor does the size of the
      // file.
      const images = Array.from(document.images);
      const imagesMb = Math.round(
        images.reduce((sum, i) => sum + (i.naturalWidth || 0) * (i.naturalHeight || 0) * 4, 0)
          / (1024 * 1024),
      );
      // SERIALISED weight of the Matrix data held by the application. It is not
      // their real footprint (a JavaScript object costs several times its JSON
      // form), but the order of magnitude answers the question "do the data
      // weigh megabytes or hundreds of them?".
      let donneesMo = "?";
      const debutJson = performance.now();
      try {
        donneesMo = String(Math.round(JSON.stringify(messages).length / (1024 * 1024)));
      } catch { /* cyclic or too large structure */ }
      const jsonMs = Math.round(performance.now() - debutJson);
      // What the core has pushed since the last reading.
      let rust = "";
      try {
        const { mesuresRust: m } = await import("../stores/moteurRustStore");
        rust = ` · cœur(fils=${m.fils} [${m.messagesFils} msg] ${Math.round(m.filsMs)} ms, salons=${m.salons} ${Math.round(m.salonsMs)} ms)`;
        Object.assign(m, { fils: 0, messagesFils: 0, filsMs: 0, salons: 0, salonsMs: 0 });
      } catch { /* moteur JS */ }
      const diagMs = Math.round(performance.now() - debutDiag);

      const line = `[Sion][mémoire] ${resumeGels()} · diag=${diagMs} ms (json ${jsonMs} ms)${rust} · messages=${total} (salons=${rooms}, max=${biggest}) · blobs vivants=${created - revoked} · canvas=${canvases.length} (~${canvasMb} Mo) · nœuds=${nodes} · images=${images.length} (~${imagesMb} Mo décodés) · données=${donneesMo} Mo · voix=${voice}`;
      console.info(line);
      void import("@tauri-apps/plugin-log")
        .then(({ info }) => info(line))
        .catch(() => { /* hors Tauri */ });
    }).catch(() => { /* store not ready yet */ });
  }, 30_000);
}
