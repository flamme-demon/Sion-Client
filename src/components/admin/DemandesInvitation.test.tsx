import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import { montage } from "../../test/interface";
import { useAuthStore } from "../../stores/useAuthStore";
import { useDemandesStore } from "../../services/demandesInvitation";
import type { DemandeInvitation } from "../../services/matrixCore";
import { DemandesInvitation } from "./DemandesInvitation";

const appels = vi.hoisted(() => ({ lire: vi.fn(), repondre: vi.fn(), creer: vi.fn(), cree: vi.fn() }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (cle: string, valeurs?: Record<string, unknown>) => (valeurs ? `${cle} ${JSON.stringify(valeurs)}` : cle) }),
}));
vi.mock("../../i18n", () => ({ default: { language: "fr" } }));
vi.mock("../../services/matrixCore", () => ({ demandesInvitation: appels.lire, repondreDemande: appels.repondre }));
vi.mock("../../services/invitationsEmises", () => ({ creerInvitation: appels.creer }));

const vue = montage();
const MOI = "@admin:sion.test";
const paul: DemandeInvitation = { salon: "!p:sion.test", event_id: "$paul", auteur: "@paul:sion.test", ts: 1, espace: "!jeux:sion.test", espace_nom: "Jeux", note: "pour Léa" };
const lea: DemandeInvitation = { salon: "!l:sion.test", event_id: "$lea", auteur: "@lea:sion.test", ts: 2 };
const afficher = () => act(async () => { vue.render(<DemandesInvitation onCree={appels.cree} />); });
const bouton = (texte: string, rang = 0) => [...vue.container.querySelectorAll("button")].filter((b) => b.textContent?.startsWith(texte))[rang];
const texte = () => vue.container.textContent ?? "";

beforeEach(() => {
  useAuthStore.setState({ credentials: { homeserverUrl: "https://sion.test", userId: MOI, accessToken: "x", deviceId: "D" } });
  useDemandesStore.setState({ demandes: null, contacts: [], chargement: false, erreur: null, ecartees: [] });
  appels.lire.mockReset().mockResolvedValue({ requests: [paul, lea], contacts: [MOI] });
  appels.repondre.mockReset().mockResolvedValue("$r");
  appels.creer.mockReset().mockResolvedValue({ lien: "https://join.sionchat.fr/inscription#z", serveur: "sion.test", expire: 4_000_000_000 });
  appels.cree.mockReset();
});

it("crée le lien pour l'espace demandé et le renvoie dans le salon du membre", async () => {
  await afficher();
  expect(texte()).toContain("admin.asks.title · 2");
  expect(texte()).toContain("« pour Léa »");
  expect(texte()).toContain('admin.asks.forSpace {"space":"Jeux"}');
  await act(async () => bouton("admin.asks.createLink")!.click());
  expect(appels.creer).toHaveBeenCalledExactlyOnceWith(MOI, "week", "!jeux:sion.test");
  expect(appels.repondre).toHaveBeenCalledExactlyOnceWith(
    "!p:sion.test", "$paul", expect.stringContaining("admin.asks.replyBody"), "https://join.sionchat.fr/inscription#z", 4_000_000_000,
  );
  expect(appels.cree).toHaveBeenCalledOnce();
});

it("refuse avec un mot facultatif, sans créer de token", async () => {
  await afficher();
  await act(async () => bouton("admin.asks.refuse", 1)!.click());
  const champ = vue.container.querySelector<HTMLInputElement>("input")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(champ, "complet");
    champ.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await act(async () => bouton("admin.asks.refuseConfirm")!.click());
  expect(appels.creer).not.toHaveBeenCalled();
  expect(appels.repondre).toHaveBeenCalledExactlyOnceWith("!l:sion.test", "$lea", expect.stringContaining("admin.asks.refusedBodyNote"), undefined, undefined, "complet");
});

it("n'affiche pas ses propres demandes et range les demandes traitées après les ouvertes", async () => {
  appels.lire.mockResolvedValue({
    requests: [{ ...lea, reponse: { par: MOI, ts: 3, lien: "l" } }, { ...paul, auteur: MOI }, paul],
    contacts: [MOI],
  });
  await afficher();
  expect(texte()).toContain("admin.asks.title · 1");
  expect(texte()).toContain('admin.asks.linkSentBy {"name":"admin"}');
  expect(texte().indexOf("paul")).toBeLessThan(texte().indexOf("lea"));
  expect(vue.container.querySelectorAll("button")).toHaveLength(3);
});
