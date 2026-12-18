import { useMemo } from "react";
import { create } from "zustand";
import { useShallow } from "zustand/react/shallow";
import { useTranslation } from "react-i18next";
import { useLiveKitStore } from "../stores/useLiveKitStore";
import { useAppStore } from "../stores/useAppStore";
import { useMatrixStore } from "../stores/useMatrixStore";
import { CAMERA_PREVIEW_KEY, cameraKey, useCameraStore } from "../services/cameraService";
import { resolveNativeDisplayName } from "../services/voiceNativeService";

export type MeetingStream = { key: string; name: string; kind: "camera" | "screen"; hasAudio: boolean };
type MeetingState = { mode: "closed" | "internal"; selection: string[] | null; focus: string | null };
export const useVideoMeetingStore = create<MeetingState>(() => ({ mode: "closed", selection: null, focus: null }));

function displayName(identity: string, name: string, room: string | null) {
  const human = name.trim();
  return human && !/^@[^:]+:[^:]+(?::.+)?$/.test(human) ? human : resolveNativeDisplayName(identity, room);
}

export function useMeetingStreams(): MeetingStream[] {
  const { t } = useTranslation();
  const local = useCameraStore((s) => s.published);
  const localIdentity = useCameraStore((s) => s.identity);
  const room = useAppStore((s) => s.connectedVoiceChannel);
  // Les niveaux audio ne changent pas ce catalogue ; aucune frame dans React.
  const peers = useLiveKitStore(useShallow((s) => s.participants
    .filter((p) => p.isCameraEnabled || p.isScreenSharing)
    .map((p) => JSON.stringify([p.identity, p.name, !!p.isCameraEnabled, p.isScreenSharing, !!p.isScreenSharingAudio]))));
  const names = useMatrixStore(useShallow(() => peers.map((p) => {
    const [identity, name] = JSON.parse(p) as [string, string];
    return displayName(identity, name, room);
  })));
  return useMemo(() => room ? [
    ...(local ? [{ key: CAMERA_PREVIEW_KEY, name: t("camera.you"), kind: "camera" as const, hasAudio: false }] : []),
    ...peers.flatMap((p, i) => {
      const [identity, , camera, screen, audio] = JSON.parse(p) as [string, string, boolean, boolean, boolean];
      return [
        ...(camera && identity !== localIdentity ? [{ key: cameraKey(identity), name: names[i], kind: "camera" as const, hasAudio: false }] : []),
        ...(screen ? [{ key: identity, name: names[i], kind: "screen" as const, hasAudio: audio }] : []),
      ];
    }),
  ] : [], [room, local, localIdentity, peers, names, t]);
}

export function selectedMeetingStreams(streams: MeetingStream[], selection: string[] | null) {
  return selection === null ? streams : streams.filter((s) => selection.includes(s.key));
}

/** Détache les flux dans la fenêtre flottante de l'application. */
export function showVideoMeeting(streams: MeetingStream[]) {
  const state = useVideoMeetingStore.getState();
  const selection = state.mode === "closed" ? null : state.selection;
  if (!selectedMeetingStreams(streams, selection).length) return;
  useVideoMeetingStore.setState({ mode: "internal", selection, focus: state.mode === "closed" ? null : state.focus });
}

export function closeVideoMeeting() {
  useVideoMeetingStore.setState({ mode: "closed", selection: null, focus: null });
}

export function toggleMeetingStream(key: string, streams: MeetingStream[]) {
  const state = useVideoMeetingStore.getState();
  const selection = selectedMeetingStreams(streams, state.selection).map((s) => s.key);
  const next = selection.includes(key) ? selection.filter((s) => s !== key) : [...selection, key];
  if (!next.length) return;
  useVideoMeetingStore.setState({ selection: next, focus: state.focus && next.includes(state.focus) ? state.focus : null });
}
