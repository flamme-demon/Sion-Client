import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import { montage } from "../../test/interface";
import { useAdminStore } from "../../stores/useAdminStore";
import { useAuthStore } from "../../stores/useAuthStore";
import { useDemandesStore } from "../../services/demandesInvitation";
import type { DemandeInvitation } from "../../services/matrixCore";
import { PasEncoreDeCompte } from "./PasEncoreDeCompte";

const appels = vi.hoisted(() => ({ lire: vi.fn(), demander: vi.fn(), lireInvitation: vi.fn(), qr: vi.fn(), creer: vi.fn() }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (cle: string, valeurs?: Record<string, unknown>) => (valeurs ? `${cle} ${JSON.stringify(valeurs)}` : cle) }),
}));
vi.mock("../../i18n", () => ({ default: { language: "fr" } }));
vi.mock("../../services/matrixCore", () => ({
  demandesInvitation: appels.lire,
  demanderInvitation: appels.demander,
  lireInvitation: appels.lireInvitation,
  qrSvg: appels.qr,
}));
vi.mock("../../services/invitationsEmises", () => ({ creerInvitation: appels.creer }));

const vue = montage();
const MOI = "@moi:sion.test";
const ESPACE = "!jeux:sion.test";
const demande = (reponse?: DemandeInvitation["reponse"]): DemandeInvitation => ({
  salon: "!demandes:sion.test", event_id: "$d1", auteur: MOI, ts: Date.UTC(2026, 11, 18), espace: ESPACE, espace_nom: "Jeux", reponse,
});
const afficher = () => act(async () => { vue.render(<PasEncoreDeCompte espaceId={ESPACE} espaceNom="Jeux" />); });
const bouton = (texte: string) => [...vue.container.querySelectorAll("button")].find((b) => b.textContent?.startsWith(texte));
const texte = () => vue.container.textContent ?? "";

beforeEach(() => {
  useAuthStore.setState({ credentials: { homeserverUrl: "https://sion.test", userId: MOI, accessToken: "x", deviceId: "D", displayName: "Moi" } });
  useAdminStore.setState({ isAdmin: false });
  useDemandesStore.setState({ demandes: null, contacts: [], chargement: false, erreur: null, ecartees: [] });
  appels.lire.mockReset().mockResolvedValue({ requests: [], contacts: ["@admin:sion.test"] });
  appels.demander.mockReset().mockResolvedValue({ room: "!demandes:sion.test", event: "$d1" });
  appels.lireInvitation.mockReset().mockResolvedValue({ serveur: "sion.test", jeton: "t", espace: ESPACE, expire: 4_000_000_000 });
  appels.qr.mockReset().mockResolvedValue("<svg/>");
  appels.creer.mockReset();
});

it("un membre demande un lien pour l'espace, puis attend la réponse", async () => {
  await afficher();
  expect(texte()).toContain("spaces.newcomer.memberHint");
  appels.lire.mockResolvedValue({ requests: [demande()], contacts: ["@admin:sion.test"] });
  await act(async () => bouton("spaces.newcomer.send")!.click());
  expect(appels.demander).toHaveBeenCalledExactlyOnceWith(
    expect.stringContaining("spaces.newcomer.body"), expect.stringContaining("spaces.newcomer.roomName"), ESPACE, "Jeux", undefined,
  );
  expect(texte()).toContain("spaces.newcomer.pending");
  expect(bouton("spaces.newcomer.send")).toBeUndefined();
});

it("montre le lien revenu avec son QR code, puis un refus et une nouvelle demande", async () => {
  appels.lire.mockResolvedValue({ requests: [demande({ par: "@admin:sion.test", ts: 1, lien: "https://join.sionchat.fr/inscription#x", expire: 4_000_000_000 })], contacts: ["@admin:sion.test"] });
  await afficher();
  expect(texte()).toContain("spaces.newcomer.ready");
  expect(texte()).toContain('"name":"admin"');
  expect(appels.qr).toHaveBeenCalledWith({ texte: "https://join.sionchat.fr/inscription#x" });
  expect(bouton("admin.invite.share")).toBeDefined();

  appels.lire.mockResolvedValue({ requests: [demande({ par: "@admin:sion.test", ts: 1, note: "complet" })], contacts: ["@admin:sion.test"] });
  await act(async () => { await useDemandesStore.getState().charger(); });
  expect(texte()).toContain("spaces.newcomer.refusedNote");
  await act(async () => bouton("spaces.newcomer.again")!.click());
  expect(texte()).toContain("spaces.newcomer.memberHint");
});

it("explique quoi faire quand le serveur ne publie aucun contact admin", async () => {
  appels.lire.mockResolvedValue({ requests: [], contacts: [] });
  await afficher();
  expect(texte()).toContain("spaces.newcomer.noContacts");
  expect(bouton("spaces.newcomer.send")).toBeUndefined();
});

it("un admin du serveur crée directement un lien qui mène à l'espace", async () => {
  useAdminStore.setState({ isAdmin: true });
  appels.creer.mockResolvedValue({ lien: "https://join.sionchat.fr/inscription#y", serveur: "sion.test", expire: 4_000_000_000 });
  await afficher();
  expect(appels.lire).not.toHaveBeenCalled();
  await act(async () => bouton("spaces.newcomer.adminCreate")!.click());
  expect(appels.creer).toHaveBeenCalledExactlyOnceWith(MOI, "week", ESPACE);
  expect(texte()).toContain("spaces.newcomer.spaceReady");
  expect(appels.qr).toHaveBeenCalledWith({ texte: "https://join.sionchat.fr/inscription#y" });
});
