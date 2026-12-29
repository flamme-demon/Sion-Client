
interface SionBridge {
  startVoiceService(channelName: string, isMuted: boolean, isDeafened: boolean): void;
  stopVoiceService(): void;
  updateVoiceService(channelName: string, isMuted: boolean, isDeafened: boolean): void;
  hasMicPermission?(): boolean;
  requestMicPermission?(): void;
  micPermissionState?(): "attente" | "accordée" | "refusée";
}

function getBridge(): SionBridge | null {
  return (window as unknown as Record<string, SionBridge>).__SION__ ?? null;
}

let serviceStarted = false;

/**
 * Android: microphone permission, asked for if needed before entering a voice
 * room. The Rust voice records through the Java microphone of WebRTC, which
 * requires it. Returns `false` when refused.
 */
export async function autoriserMicro(): Promise<boolean> {
  const bridge = getBridge();
  if (!bridge?.hasMicPermission || !bridge.requestMicPermission || !bridge.micPermissionState) return true;
  if (bridge.hasMicPermission()) return true;
  bridge.requestMicPermission();
  // The Android dialog answers the activity: wait for its answer.
  const limite = Date.now() + 120_000;
  while (Date.now() < limite) {
    await new Promise((r) => setTimeout(r, 250));
    const etat = bridge.micPermissionState();
    if (etat !== "attente") return etat === "accordée";
  }
  return false;
}

export function startVoiceService(channelName: string, isMuted: boolean, isDeafened: boolean) {
  const bridge = getBridge();
  if (bridge) {
    try {
      bridge.startVoiceService(channelName, isMuted, isDeafened);
      serviceStarted = true;
      // The audio output (headset, otherwise speaker) is chosen by the call
      // service itself: forcing the speaker here would override a Bluetooth
      // headset.
    } catch (e) {
      console.warn("[Sion] Voice service start error:", e);
    }
  }
}

export function stopVoiceService() {
  serviceStarted = false;
  const bridge = getBridge();
  if (bridge) {
    try { bridge.stopVoiceService(); } catch (e) {
      console.warn("[Sion] Voice service stop error:", e);
    }
  }
}

/** Start the Android ntfy push listener service */
export function startPushListener(topicUrl: string) {
  const bridge = getBridge();
  if (bridge) {
    try { (bridge as unknown as { startPushListener: (url: string) => void }).startPushListener(topicUrl); } catch { /* ignore */ }
  }
}

/** Stops listening to ntfy (sign-out). */
export function stopPushListener() {
  const bridge = getBridge();
  if (bridge) {
    try { (bridge as unknown as { stopPushListener: () => void }).stopPushListener(); } catch { /* ignore */ }
  }
}

export function updateVoiceService(channelName: string, isMuted: boolean, isDeafened: boolean) {
  if (!serviceStarted) return;
  const bridge = getBridge();
  if (bridge) {
    try { bridge.updateVoiceService(channelName, isMuted, isDeafened); } catch (e) {
      console.warn("[Sion] Voice service update error:", e);
    }
  }
}
