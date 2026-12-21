import { act } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({
  sonderEntrees: vi.fn(), verifierNom: vi.fn(), jetonInscriptionValide: vi.fn(), lireInvitation: vi.fn(),
  inscrire: vi.fn(), connecter: vi.fn(), entrerParNavigateur: vi.fn(), annulerEntree: vi.fn(async () => {}), renvoyerCourriel: vi.fn(async () => {}),
  retourNavigateur: vi.fn(async () => true), etatConnexion: vi.fn(),
  suivre: { envoyer: (_suivi: unknown) => {} },
}));
const ouvrir = vi.hoisted(() => vi.fn(async () => {}));
vi.mock("../i18n", () => import("../test/traductions"));
vi.mock("../services/moteur", () => ({ moteurRust: () => true }));
vi.mock("../utils/plateforme", () => ({ SUR_ANDROID: true, plateformeLocale: () => "android" }));
vi.mock("../utils/openExternal", () => ({ openExternalUrl: ouvrir }));
vi.mock("../services/demarrage", () => ({ terminerDemarrage: vi.fn() }));
vi.mock("../components/qr/ScannerQr", () => ({ ScannerQr: ({ titre }: { titre: string }) => <div data-scanner>{titre}</div> }));
vi.mock("../services/espacesService", () => ({ lienEspace: vi.fn(), rejoindreEspace: vi.fn() }));
vi.mock("../stores/useEspacesStore", () => ({ useEspacesStore: { getState: () => ({ choisir: vi.fn() }) } }));
vi.mock("../stores/useMatrixStore", () => ({ useMatrixStore: { getState: () => ({ connectionStatus: "connecting", channels: [] }) } }));
vi.mock("../stores/useAdminStore", () => ({ useAdminStore: { getState: () => ({ reset: vi.fn() }) } }));
vi.mock("../services/sessionPersist", () => ({ mirrorSessionToAppData: vi.fn() }));
vi.mock("../services/matrixService", () => ({
  fetchDisplayName: vi.fn(async () => "Neo"), getAvatarUrl: vi.fn(async () => null), checkSuspended: vi.fn(async () => true),
}));
vi.mock("../services/matrixCore", () => ({
  ...core,
  surEntree: async (rappel: (suivi: unknown) => void) => { core.suivre.envoyer = rappel; return () => {}; },
}));

import { montage } from "../test/interface";
import { INJOIGNABLE, type Entrees, type Porte } from "../services/entree";
import { installerLiensEntrants, useInvitationStore } from "../services/invitationEntrante";
import { useAuthStore } from "../stores/useAuthStore";
import { LoginPage } from "./LoginPage";

const vue = montage();
const porte = (genre: Porte["genre"], reste: Partial<Porte> = {}): Porte => ({ genre, jeton: genre === "invitation", courriel: false, captcha: false, conditions: false, ...reste });
const serveur = (reste: Partial<Entrees>): Entrees => ({
  ...INJOIGNABLE, joignable: true, logiciel: "Continuwuity 26.9.0", connexion: { motDePasse: true, navigateur: false, fournisseurs: [] }, ...reste,
});
const texte = () => vue.container.textContent ?? "";
const bouton = (nom: string) => [...vue.container.querySelectorAll("button")].find((b) => b.textContent === nom);
const champ = (nom: string) => {
  const label = [...vue.container.querySelectorAll("label")].find((l) => l.textContent === nom);
  return label && vue.container.querySelector<HTMLInputElement>(`[id="${label.htmlFor}"]`);
};
const attendre = (ms: number) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
const cliquer = async (nom: string) => { await act(async () => bouton(nom)!.click()); await attendre(0); };
async function saisir(nom: string, valeur: string, apres = 500) {
  const cible = champ(nom)!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(cible, valeur);
    cible.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await attendre(apres);
}
async function ouvrirInscription(entrees: Entrees) {
  core.sonderEntrees.mockResolvedValue(entrees);
  await vue.render(<LoginPage />);
  await attendre(0);
  await cliquer("Créer un compte");
}

beforeEach(() => {
  vi.useFakeTimers();
  localStorage.clear();
  localStorage.setItem("sion_last_homeserver", "https://sion.test");
  for (const f of Object.values(core)) if (typeof f === "function") f.mockReset();
  core.annulerEntree.mockResolvedValue(undefined);
  core.verifierNom.mockResolvedValue({ type: "libre" });
  core.jetonInscriptionValide.mockResolvedValue(true);
  core.lireInvitation.mockResolvedValue(null);
  core.etatConnexion.mockResolvedValue({ etat: "connecte", utilisateur: "@neo:sion.test", appareil: "TEL", navigateur: false });
  ouvrir.mockClear();
  useAuthStore.setState({ credentials: null, isLoading: false, error: null, isSuspended: false, compteCree: false });
  useInvitationStore.setState({ invitation: null, dejaConnecte: null });
  return () => vi.useRealTimers();
});

describe("connexion", () => {
  it("propose le QR code d'abord, puis le mot de passe", async () => {
    core.sonderEntrees.mockResolvedValue(serveur({}));
    core.connecter.mockRejectedValue("[403 / M_FORBIDDEN] Invalid password");
    await vue.render(<LoginPage />);
    await attendre(0);
    expect(core.sonderEntrees).toHaveBeenCalledWith("https://sion.test");
    expect(texte()).toContain("ou à la main");
    expect(texte()).toContain("Continuwuity");
    expect(bouton("Se connecter")!.disabled).toBe(true);
    await saisir("Identifiant", "neo");
    await saisir("Mot de passe", "court");
    await cliquer("Se connecter");
    expect(core.connecter).toHaveBeenCalledWith("https://sion.test", "neo", "court");
    expect(vue.container.querySelector("[role=alert]")!.textContent).toBe("Identifiant ou mot de passe incorrect.");
  });

  it("ne demande pas de mot de passe quand le serveur a sa page", async () => {
    core.sonderEntrees.mockResolvedValue(serveur({ page: "compte.sion.test", connexion: { motDePasse: false, navigateur: true, fournisseurs: [] } }));
    let refuser = (_e: unknown) => {};
    core.entrerParNavigateur.mockReturnValue(new Promise((_, non) => { refuser = non; }));
    await vue.render(<LoginPage />);
    await attendre(0);
    expect(champ("Mot de passe")).toBeUndefined();
    expect(texte()).toContain("ou dans le navigateur");
    await cliquer("Continuer dans le navigateur");
    expect(core.entrerParNavigateur).toHaveBeenCalledWith("https://sion.test", null, false);
    await act(async () => core.suivre.envoyer({ type: "page", url: "https://compte.sion.test/authorize", motif: "connexion" }));
    expect(ouvrir).toHaveBeenCalledExactlyOnceWith("https://compte.sion.test/authorize");
    expect(texte()).toContain("Termine dans ton navigateur");
    await cliquer("Annuler");
    expect(core.annulerEntree).toHaveBeenCalledOnce();
    await act(async () => refuser("M_SION_ANNULEE"));
    expect(vue.container.querySelector("[role=alert]")).toBeNull();
    expect(bouton("Continuer dans le navigateur")!.disabled).toBe(false);
  });

  it("dit qu'un serveur ne répond pas et le redemande", async () => {
    core.sonderEntrees.mockRejectedValueOnce("délai dépassé").mockResolvedValue(serveur({}));
    await vue.render(<LoginPage />);
    await attendre(0);
    expect(texte()).toContain("Sion ne joint pas ce serveur");
    expect(champ("Identifiant")).toBeUndefined();
    await cliquer("Réessayer");
    expect(champ("Identifiant")).toBeTruthy();
  });
});

describe("inscription", () => {
  it("annonce l'invitation, vérifie le token puis crée le compte", async () => {
    await ouvrirInscription(serveur({ portes: [porte("invitation")] }));
    expect(texte()).toContain("Ce serveur est sur invitation");
    expect(champ("Identifiant")).toBeUndefined();
    core.jetonInscriptionValide.mockResolvedValueOnce(false);
    await saisir("Lien ou token d'invitation", "vieux");
    await cliquer("Continuer");
    expect(texte()).toContain("Ce token ne vaut plus");
    await saisir("Lien ou token d'invitation", "bon");
    await cliquer("Continuer");
    expect(texte()).toContain("sion.test, sur invitation");
    await saisir("Identifiant", "néo");
    expect(texte()).toContain("Pas permis : « é »");
    expect(core.verifierNom).not.toHaveBeenCalled();
    await saisir("Identifiant", "Neo");
    expect(core.verifierNom).toHaveBeenCalledWith("https://sion.test", "neo");
    expect(texte()).toContain("« neo » est libre");
    await saisir("Mot de passe", "court");
    expect(bouton("Créer mon compte")!.disabled).toBe(true);
    await saisir("Mot de passe", "assez-long");
    await cliquer("Créer mon compte");
    expect(core.inscrire).toHaveBeenCalledWith("https://sion.test", { identifiant: "neo", motDePasse: "assez-long", jeton: "bon", courriel: undefined, conditions: false });
    expect(useAuthStore.getState()).toMatchObject({ isSuspended: true, compteCree: true });
  });

  it("signale sur le champ un identifiant pris entre-temps, sans rien effacer", async () => {
    await ouvrirInscription(serveur({ portes: [porte("libre")] }));
    core.inscrire.mockRejectedValue("[400 / M_USER_IN_USE] déjà pris");
    await cliquer("Continuer");
    await saisir("Identifiant", "neo");
    await saisir("Mot de passe", "assez-long");
    await cliquer("Créer mon compte");
    expect(texte()).toContain("« neo » est déjà pris sur sion.test.");
    expect(champ("Mot de passe")!.value).toBe("assez-long");
  });

  it("demande l'e-mail, les conditions et les règles du serveur", async () => {
    await ouvrirInscription(serveur({
      portes: [porte("courriel", { courriel: true, conditions: true })],
      politique: { ...INJOIGNABLE.politique, longueur: 12, chiffre: true },
      conditions: [{ langues: { fr: { nom: "Conditions", url: "https://sion.test/cgu" } } }],
    }));
    core.inscrire.mockReturnValue(new Promise(() => {}));
    await cliquer("Continuer");
    await saisir("Identifiant", "neo");
    await saisir("Adresse e-mail", "neo+sion@exemple.org");
    await saisir("Mot de passe", "matrice-verte");
    expect(texte()).toContain("un chiffre");
    await saisir("Mot de passe", "matrice-verte-42");
    expect(bouton("Créer mon compte")!.disabled).toBe(true);
    await act(async () => vue.container.querySelector<HTMLInputElement>("input[type=checkbox]")!.click());
    await cliquer("Conditions");
    expect(ouvrir).toHaveBeenCalledWith("https://sion.test/cgu");
    await cliquer("Créer mon compte");
    expect(core.inscrire.mock.calls[0][1]).toMatchObject({ courriel: "neo+sion@exemple.org", conditions: true });
    await act(async () => core.suivre.envoyer({ type: "courriel", adresse: "neo+sion@exemple.org", envois: 2 }));
    expect(texte()).toContain("E-mail renvoyé");
  });

  it("explique un serveur fermé et laisse coller une invitation", async () => {
    await ouvrirInscription(serveur({ refus: "fermee" }));
    expect(texte()).toContain("Aucune inscription possible pour le moment");
    expect(champ("Nouveau lien d'invitation")).toBeTruthy();
    expect(champ("Mot de passe")).toBeUndefined();
  });

  it("propose un bouton par fournisseur", async () => {
    core.entrerParNavigateur.mockReturnValue(new Promise(() => {}));
    await ouvrirInscription(serveur({ portes: [porte("fournisseur")], connexion: { motDePasse: true, navigateur: false, fournisseurs: [{ id: "oidc-k", nom: "Keycloak" }, { id: "oidc-g", nom: "GitHub" }] } }));
    await cliquer("Continuer avec GitHub");
    expect(core.entrerParNavigateur).toHaveBeenCalledWith("https://sion.test", { id: "oidc-g", nom: "GitHub" }, true);
  });
});

describe("liens reçus par Android", () => {
  it("une invitation mène droit au compte, une invitation usée s'explique", async () => {
    core.sonderEntrees.mockResolvedValue(serveur({ portes: [porte("invitation")] }));
    useInvitationStore.getState().recevoir({ serveur: "autre.test", jeton: "abc" }, false);
    await vue.render(<LoginPage />);
    await attendre(0);
    expect(core.sonderEntrees).toHaveBeenCalledExactlyOnceWith("https://autre.test");
    expect(core.jetonInscriptionValide).toHaveBeenCalledWith("https://autre.test", "abc");
    expect(texte()).toContain("autre.test, sur invitation");
    core.jetonInscriptionValide.mockResolvedValue(false);
    await act(async () => useInvitationStore.getState().recevoir({ serveur: "autre.test", jeton: "use" }, false));
    await attendre(0);
    expect(texte()).toContain("Cette invitation ne vaut plus");
    expect(champ("Nouveau lien d'invitation")!.value).toBe("");
  });

  it("le retour du navigateur va au moteur, jamais au journal", async () => {
    const journal = [vi.spyOn(console, "info"), vi.spyOn(console, "warn")].map((s) => s.mockImplementation(() => {}));
    core.retourNavigateur.mockResolvedValue(true);
    const retirer = installerLiensEntrants(() => false);
    const lien = "fr.sionchat.join.sion:/retour?code=secret&state=x";
    (window as unknown as { __SION_LIEN__: (l: string) => void }).__SION_LIEN__(lien);
    await attendre(0);
    expect(core.retourNavigateur).toHaveBeenCalledExactlyOnceWith(lien);
    expect(core.lireInvitation).not.toHaveBeenCalled();
    expect(JSON.stringify(journal.flatMap((s) => s.mock.calls))).not.toContain("secret");
    retirer();
  });
});
