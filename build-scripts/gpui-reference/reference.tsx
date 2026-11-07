// Visual reference using the production React components. No App/session
// lifecycle is mounted; the capture runner blocks every non-local request.
import React from "react";
import { createRoot } from "react-dom/client";
import "highlight.js/styles/github-dark.css";
import "../../src/index.css";
import type { Channel, Message } from "../../src/types/matrix";

async function main() {
  const [{ useAuthStore }, { useMatrixStore }, { useAppStore }, { useLayoutStore },
    { useEspacesStore }, { useSettingsStore }, { useAdminStore }, { default: i18n },
    { Sidebar }, { MainArea }] = await Promise.all([
    import("../../src/stores/useAuthStore"), import("../../src/stores/useMatrixStore"),
    import("../../src/stores/useAppStore"), import("../../src/stores/useLayoutStore"),
    import("../../src/stores/useEspacesStore"), import("../../src/stores/useSettingsStore"),
    import("../../src/stores/useAdminStore"), import("../../src/i18n"),
    import("../../src/components/layout/Sidebar"), import("../../src/components/layout/MainArea"),
  ]);
  await i18n.changeLanguage("fr");
  const user = "@apercu:sion.test";
  const channels: Channel[] = ["Général", "Annonces", "Développement", "Le salon", "Jeux et détente"].map((name, i) => ({
    id: `!preview-${i}:sion.test`, name, hasVoice: i > 2, voiceUsers: [], createdAt: i,
    lastActivity: 0, membership: "join", isSpace: false, isDM: false, isSoundboard: false,
  }));
  const room = channels[0].id;
  channels.push({ id: "!preview-space:sion.test", name: "La communauté", hasVoice: false,
    voiceUsers: [], createdAt: 0, lastActivity: 0, isSpace: true, membership: "join",
    boardRoomId: "!preview-board:sion.test", spaceChildren: channels.map((c) => c.id) });
  const messages: Message[] = [
    ["Camille", "Bonjour tout le monde 👋\n\nQui est disponible ce soir ?"],
    ["Alex", "Salut ! Je serai là vers 20 h.\nOn se retrouve dans **Le salon** ?"],
    ["Aperçu", "Parfait, ça me va. J'ai aussi ajouté quelques sons à la bibliothèque. 🎵"],
    ["Camille", "Super ! On pourra regarder les nouveautés ensemble."],
    ["Alex", '```rust\nfn main() {\n    println!("Bienvenue sur Sion");\n}\n```'],
  ].map(([name, text], i) => ({ id: `preview-${i}`, eventId: `$preview-${i}`,
    senderId: name === "Aperçu" ? user : `@${name.toLowerCase()}:sion.test`,
    user: name, role: "user", time: `09:0${i * 2}`, ts: 1793952000000 + i * 120000, text }));
  const {__setMatrixClientForTest}=await import("../../src/services/matrixService");
  const boardEvents = [["C'est pas faux","Films/Kaamelott","🏰"],["Bravo !","Réactions","👏"],["Mission accomplie","Jeux","🎮"],["Coucou","Réactions","👋"],["La fête","Musique","🎉"],["Suspense","Films","🎬"]].map(([label,category,emoji],i)=>({getId:()=>`$sound-${i}`,getContent:()=>({msgtype:"m.audio",body:`sound-${i}.ogg`,url:`mxc://sion.test/sound-${i}`,"com.sion.soundboard":{label,category,emoji,gain_pct:100},info:{mimetype:"audio/ogg",size:42000,duration:2400}}),getTs:()=>1793952000000,getSender:()=>user,getType:()=>"m.room.message",isRedacted:()=>false}));
  const memeEvents=["Ça alors !","Victoire","On y va","Pause café"].map((label,i)=>({getId:()=>`$meme-${i}`,getContent:()=>({msgtype:"m.video",body:label,url:`mxc://sion.test/meme-${i}`,"com.sion.meme":{label,category:i%2?"Jeux":"Réactions",emoji:"🎬",gain_pct:100},info:{duration:3000,w:256,h:256,thumbnail_url:"mxc://sion.test/meme-preview"}}),getTs:()=>1793952000000,getSender:()=>user,getType:()=>"m.room.message",isRedacted:()=>false}));
  const boardTimeline={getEvents:()=>[...boardEvents,...memeEvents],getPaginationToken:()=>null};
  const fakeRoom=(id:string)=>({roomId:id,currentState:{getStateEvents:(type:string)=>type==="com.sion.space"?{getContent:()=>({board_room_id:"!preview-board:sion.test"})}:null},getMember:(who:string)=>({userId:who,name:who,powerLevel:0}),getMembers:()=>[],getJoinedMembers:()=>[],getMyMembership:()=>"join",getUnreadNotificationCount:()=>0,getOrCreateFilteredTimelineSet:()=>({getLiveTimeline:()=>boardTimeline}),getLiveTimeline:()=>id==="!preview-board:sion.test"?boardTimeline:({getEvents:()=>[]}),getAccountData:()=>undefined,getReceiptsForEvent:()=>[],getReadReceiptForUserId:()=>null,getEventReadUpTo:()=>null,getLastLiveEvent:()=>null,findEventById:()=>undefined,hasEncryptionStateEvent:()=>false});
  __setMatrixClientForTest({getUserId:()=>user,getDomain:()=>"sion.test",mxcUrlToHttp:()=>"http://127.0.0.1:5187/branding/favicon.png",getDeviceId:()=>"APERCU",getRoom:fakeRoom,getRooms:()=>[],getUser:()=>null,getHomeserverUrl:()=>"https://sion.test",isRoomEncrypted:()=>false,getPushActionsForEvent:()=>null,sendTyping:async()=>{},sendReadReceipt:async()=>{},on:()=>{},off:()=>{}} as never);
  useAuthStore.setState({ credentials: { userId: user, deviceId: "APERCU", displayName: "Aperçu",
    homeserverUrl: "https://sion.test", accessToken: "" } });
  useAdminStore.setState({ isAdmin: false });
  useMatrixStore.setState({ channels, messages: { [room]: messages }, currentUserId: user,
    isConnected: true, needsVerification: false });
  useAppStore.setState({ activeChannel: room, connectedVoiceChannel: null });
  useSettingsStore.setState({ sidebarView: "channels", channelSort: "created" });
  useEspacesStore.setState({ utilisateur: user, espaceActif: "!preview-space:sion.test" });
  const scenario = new URL(location.href).searchParams.get("scenario") ?? "shell";
  useLayoutStore.setState({ panneaux: scenario.startsWith("soundboard") ? ["soundboard"] : scenario.startsWith("memeboard") ? ["memeboard"] : [], panneau: null, positionsPanneaux: {soundboard: scenario.endsWith("bottom") ? "bottom" : "right", memeboard: scenario.endsWith("bottom") ? "bottom" : "right"}, sidebarWidth: 260,
    sidebarMode: scenario === "rail" ? "rail" : scenario === "hidden" ? "hidden" : "full",
    sidebarSide: scenario === "sidebar-right" ? "right" : "left",
    positionEspaces: scenario.startsWith("nav-") ? scenario.slice(4) as "left" : "bottom" });
  if (scenario.startsWith("soundboard") || scenario.startsWith("memeboard")) useAppStore.setState({connectedVoiceChannel:channels[3].id});
  const root = createRoot(document.getElementById("root")!);
  const side = <Sidebar />;
  const Settings = scenario.startsWith("settings-")
    ? (await import("../../src/components/layout/SettingsPanel")).SettingsPanel : null;
  root.render(<div className="app-root app-root--desktop">
    {scenario !== "sidebar-right" && side}<MainArea />{scenario === "sidebar-right" && side}
    {Settings && <Settings />}
  </div>);
  await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  if (Settings) {
    const panel = document.querySelector(".app-root")!.lastElementChild!;
    panel.setAttribute("data-reference-settings", "");
    const tab = scenario.slice("settings-".length);
    const title = i18n.t(`settings.tab${tab.charAt(0).toUpperCase() + tab.slice(1)}`);
    const button = [...panel.querySelectorAll("button")].find((entry) => entry.textContent?.includes(title));
    if (!button) throw new Error(`Onglet de réglages absent : ${tab}`);
    button.click();
  }
  await document.fonts.ready;
  Object.assign(window, { __SION_REFERENCE_READY__: true });
}
main().catch((error) => {
  Object.assign(window, { __SION_REFERENCE_ERROR__: String(error?.stack ?? error) });
  document.getElementById("root")!.textContent = String(error);
});
