import { beforeEach, expect, it, vi } from "vitest";
import { montage } from "../../test/interface";
import { useAppStore } from "../../stores/useAppStore";
import { useLayoutStore } from "../../stores/useLayoutStore";
import { useMatrixStore } from "../../stores/useMatrixStore";
import type { Channel } from "../../types/matrix";
import { ChatHeader } from "./ChatHeader";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }), initReactI18next: { type: "3rdParty", init: () => {} } }));
vi.mock("../../hooks/useIsMobile", () => ({ useIsMobile: () => true }));

const vue = montage();
const salon = (id: string, plus: Partial<Channel> = {}) => ({ id, name: id, hasVoice: false, voiceUsers: [], createdAt: 0, lastActivity: 0, ...plus }) as Channel;
const boutons = () => [...vue.container.querySelectorAll(".sion-chat-mobile-panneaux button")].map((b) => b.getAttribute("aria-label"));
beforeEach(() => {
  useLayoutStore.setState({ panneau: null, panneaux: [] });
  useAppStore.setState({ activeChannel: "!vocal", connectedVoiceChannel: null });
  useMatrixStore.setState({ channels: [salon("!vocal", { hasVoice: true }), salon("!texte"), salon("!mp", { isDM: true })] });
});

it.each([
  ["!vocal", ["transcript.title", "members.title"]],
  ["!texte", ["members.title"]],
  ["!mp", []],
])("au téléphone, l'en-tête de %s ouvre ses panneaux", async (id, attendus) => {
  useAppStore.setState({ activeChannel: id });
  await vue.render(<ChatHeader />);
  expect(boutons()).toEqual(attendus);
});

it("ouvre puis referme la liste des membres", async () => {
  await vue.render(<ChatHeader />);
  await vue.click('[aria-label="members.title"]');
  expect(useLayoutStore.getState().panneau).toBe("members");
  await vue.click('[aria-label="members.title"]');
  expect(useLayoutStore.getState().panneau).toBeNull();
});
