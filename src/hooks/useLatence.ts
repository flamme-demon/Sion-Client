import { useEffect, useState } from "react";

/**
 * Latency to the voice server (round trip measured by WebRTC), read every 2 s
 * during a call.
 */
export function useLatence(actif: boolean): number | null {
  const [ms, setMs] = useState<number | null>(null);
  useEffect(() => {
    if (!actif) return;
    let vivant = true;
    const lire = () => {
      void import("@tauri-apps/api/core")
        .then(({ invoke }) => invoke<number | null>("voice_native_latence"))
        .then((v) => { if (vivant) setMs(v ?? null); })
        .catch(() => {});
    };
    lire();
    const minuteur = setInterval(lire, 2000);
    return () => { vivant = false; clearInterval(minuteur); };
  }, [actif]);
  return actif ? ms : null;
}
