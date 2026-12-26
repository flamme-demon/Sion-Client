import { useCallback, lazy, Suspense, useState, type DragEvent } from "react";
import { ChatHeader } from "../chat/ChatHeader";
import { CameraLifecycle } from "../chat/CameraControls";
import { CameraStrip } from "../chat/CameraStrip";
import { VideoMeeting } from "../chat/VideoMeeting";
import { PinnedBar } from "../chat/PinnedBar";
import { TranscriptInviteBanner } from "../chat/TranscriptInviteBanner";
import { MessageList } from "../chat/MessageList";
import { ChatInput } from "../chat/ChatInput";
import { IndicateurFrappe } from "../chat/IndicateurFrappe";
import { ApercuMessage } from "../chat/ApercuMessage";
import { DropZone } from "../chat/DropZone";
import { Bulle } from "./Bulle";
import { PanneauLateral, CiblesModules } from "./PanneauLateral";
import { RailServeurs } from "./RailServeurs";
import { useLayoutStore } from "../../stores/useLayoutStore";
import { useAppStore } from "../../stores/useAppStore";
import { useLiveKitStore } from "../../stores/useLiveKitStore";
import { useIsMobile } from "../../hooks/useIsMobile";
import { usePanneauxVisibles } from "../../hooks/usePanneauxVisibles";
import { MOBILE_VOICE_BAR_HEIGHT } from "../mobile/MobileVoiceBar";

// The screen share view only joins the bundle with the first active share
// (memory). Without a share it rendered `null` anyway; the `hasActiveShare`
// guard reproduces exactly this condition.
const ScreenShareView = lazy(() =>
  import("../chat/ScreenShareView").then((m) => ({ default: m.ScreenShareView })),
);

export function MainArea() {
  const setDraggingOver = useAppStore((s) => s.setDraggingOver);
  const addPendingFile = useAppStore((s) => s.addPendingFile);
  const connectedVoice = useAppStore((s) => s.connectedVoiceChannel);
  const isMobile = useIsMobile();
  const positionEspaces = useLayoutStore((s) => s.positionEspaces);
  const panneauxVisibles = usePanneauxVisibles();
  const positionsPanneaux = useLayoutStore((s) => s.positionsPanneaux);
  const panneauxDesDeuxCotes = panneauxVisibles.some((id) => positionsPanneaux[id] === "left")
    && panneauxVisibles.some((id) => (positionsPanneaux[id] ?? "right") === "right");
  // **Sticky** gate of the lazy chunk: the view is mounted as soon as a share
  // is seen and stays mounted (its early return handles the absence of a
  // share). Without this latch, a new share that makes the flag flicker in the
  // store would unmount the view and lose the picture and the layout.
  const hasActiveShare = useLiveKitStore((s) => s.participants.some((p) => p.isScreenSharing));
  const [shareViewMounted, setShareViewMounted] = useState(hasActiveShare);
  if (hasActiveShare && !shareViewMounted) setShareViewMounted(true);
  // The backgrounds of the chat and of the panels are set in the appearance.

  const handleDragOver = useCallback((e: DragEvent) => {
    if (useLayoutStore.getState().panneauEnDeplacement) return;
    e.preventDefault();
    setDraggingOver(true);
  }, [setDraggingOver]);

  const handleDragLeave = useCallback((e: DragEvent) => {
    if (useLayoutStore.getState().panneauEnDeplacement) return;
    if (e.currentTarget === e.target || !e.currentTarget.contains(e.relatedTarget as Node)) {
      setDraggingOver(false);
    }
  }, [setDraggingOver]);

  const handleDrop = useCallback((e: DragEvent) => {
    if (useLayoutStore.getState().panneauEnDeplacement) return;
    e.preventDefault();
    setDraggingOver(false);
    const files = e.dataTransfer.files;
    for (const file of Array.from(files)) {
      addPendingFile(file);
    }
  }, [setDraggingOver, addPendingFile]);

  const needsVoiceBarPadding = isMobile && !!connectedVoice;

  const conversation = <>
    <CameraLifecycle />
    <VideoMeeting />
    <ChatHeader />
    <PinnedBar />
    <TranscriptInviteBanner />
    {shareViewMounted && <Suspense fallback={null}><ScreenShareView /></Suspense>}
    {connectedVoice && <CameraStrip />}
    <MessageList />
    <IndicateurFrappe />
    <ChatInput />
    <DropZone />
    <ApercuMessage />
  </>;

  return (
    <div
      className="flex-1 flex flex-col min-w-0 relative"
      style={needsVoiceBarPadding ? { paddingBottom: MOBILE_VOICE_BAR_HEIGHT } : undefined}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
    >
      {isMobile ? (
        <div className="flex-1 flex flex-col min-w-0 relative" style={{ isolation: "isolate", minHeight: 0 }}>
          {conversation}
        </div>
      ) : (
        <div className="sion-main-area" style={{ display: "flex", flexDirection: "column", gap: "var(--sion-bulle-ecart)", flex: 1, minHeight: 0, minWidth: 0, position: "relative" }}>
          {positionEspaces === "top" && <RailServeurs zone="top" />}
          <PanneauLateral zone="top" />
          <div className={`sion-conversation-et-panneaux${panneauxDesDeuxCotes ? " sion-panneaux-deux-cotes" : ""}`}>
            {positionEspaces === "left" && <RailServeurs zone="left" />}
            <PanneauLateral zone="left" />
            <Bulle as="main" className="sion-conversation" style={{ flex: 1 }}>{conversation}</Bulle>
            <PanneauLateral zone="right" />
            {positionEspaces === "right" && <RailServeurs zone="right" />}
          </div>
          <PanneauLateral zone="bottom" />
          {positionEspaces === "bottom" && <RailServeurs zone="bottom" />}
          <CiblesModules />
        </div>
      )}
    </div>
  );
}
