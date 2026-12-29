import { connectVoiceNativeVideoStream, type VoiceNativeBinaryFrame } from "./voiceNativeService";

// A single transport for every preview, with no React state per frame.
const listeners = new Map<string, Set<(frame: VoiceNativeBinaryFrame) => void>>();
let closeStream: (() => void) | null = null;

export function subscribeVideoFrames(key: string, callback: (frame: VoiceNativeBinaryFrame) => void) {
  const set = listeners.get(key) ?? new Set();
  listeners.set(key, set.add(callback));
  closeStream ??= connectVoiceNativeVideoStream((frame) => listeners.get(frame.sender)?.forEach((f) => f(frame)));
  let removed = false;
  return () => {
    if (removed) return;
    removed = true;
    set.delete(callback);
    if (!set.size) listeners.delete(key);
    if (!listeners.size) { closeStream?.(); closeStream = null; }
  };
}
