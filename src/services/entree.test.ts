import { describe, expect, it, vi } from "vitest";

vi.mock("../i18n", () => import("../test/traductions"));
vi.mock("./matrixService", () => ({ getRegistrationFlows: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

import {
  adresseServeur, caracteresRefuses, codeErreur, courrielComplet, documentPour, lireEntrees, motDePasseAccepte,
  nomInscription, nomServeur, phraseErreur, POLITIQUE_SION, reglesMotDePasse,
} from "./entree";
import { definirMoteur } from "./moteur";

// Mêmes cas que les tests de sion-matrix/src/entree.rs.
describe("règles de saisie", () => {
  it("réduit l'identifiant à ce que le serveur enregistre", () => {
    expect(nomInscription(" Narkowmob ")).toBe("narkowmob");
    expect(nomInscription("@Lea:sionchat.fr")).toBe("lea");
    expect(caracteresRefuses("neo._=-/+42")).toEqual([]);
    expect(caracteresRefuses("néo né É")).toEqual(["é", " ", "É"]);
  });

  it("accepte les adresses avec +, points, accents et sous-domaines", () => {
    for (const bon of ["neo@exemple.org", "neo+sion@exemple.org", "n.e.o@mail.exemple.co.uk", "léa@exemple.fr"]) expect(courrielComplet(bon), bon).toBe(true);
    for (const mauvais of ["", "neo", "neo@", "@exemple.org", "neo@exemple", "neo@exemple.", "neo@.org", "ne o@exemple.org", "a@b@c.fr"]) expect(courrielComplet(mauvais), mauvais).toBe(false);
  });

  it("coche les règles de Sion et du serveur", () => {
    expect(motDePasseAccepte(POLITIQUE_SION, "1234567")).toBe(false);
    expect(motDePasseAccepte(POLITIQUE_SION, "12345678")).toBe(true);
    // Compté en caractères, pas en unités UTF-16.
    expect(motDePasseAccepte(POLITIQUE_SION, "😀😀😀😀")).toBe(false);
    const stricte = { longueur: 12, chiffre: true, symbole: true, minuscule: true, majuscule: true };
    expect(reglesMotDePasse(stricte, "matrice").map((r) => r.ok)).toEqual([false, false, false, true, false]);
    expect(motDePasseAccepte(stricte, "Matrice-verte-42")).toBe(true);
    expect(reglesMotDePasse(stricte, "")[0].texte).toBe("12 caractères au moins");
  });

  it("montre le nom du serveur et lui parle en https, sauf demande contraire", () => {
    expect(nomServeur(" https://Sionchat.fr/ ")).toBe("sionchat.fr");
    expect(adresseServeur("sionchat.fr")).toBe("https://sionchat.fr");
    expect(adresseServeur("http://127.0.0.1:6167/")).toBe("http://127.0.0.1:6167");
    expect(adresseServeur("https://")).toBe("");
  });

  it("choisit la langue d'un document, sinon l'anglais, sinon la première", () => {
    const texte = (nom: string) => ({ nom, url: `https://exemple.org/${nom}` });
    expect(documentPour({ langues: { fr: texte("fr"), en: texte("en") } }, "fr")?.nom).toBe("fr");
    expect(documentPour({ langues: { de: texte("de"), en: texte("en") } }, "fr")?.nom).toBe("en");
    expect(documentPour({ langues: { de: texte("de") } }, "fr")?.nom).toBe("de");
  });
});

describe("erreurs", () => {
  it("lit le code du cœur Rust comme celui du moteur JS", () => {
    expect(codeErreur("[403 / M_FORBIDDEN] Invalid password")).toBe("M_FORBIDDEN");
    expect(codeErreur({ data: { errcode: "M_USER_IN_USE" } })).toBe("M_USER_IN_USE");
    expect(codeErreur("connexion coupée")).toBeUndefined();
  });

  it("distingue un mot de passe refusé d'un serveur fermé", () => {
    expect(phraseErreur("M_FORBIDDEN", "sion.test", false)).toBe("Identifiant ou mot de passe incorrect.");
    expect(phraseErreur("M_FORBIDDEN", "sion.test", true)).toContain("sion.test");
    expect(phraseErreur("M_SION_NAVIGATEUR accès refusé", "sion.test", false)).toContain("accès refusé");
    expect(phraseErreur("autre chose", "sion.test", false)).toBeNull();
  });
});

describe("lireEntrees", () => {
  it("dit le serveur injoignable quand le cœur échoue", async () => {
    definirMoteur("rust");
    const { invoke } = await import("@tauri-apps/api/core");
    vi.mocked(invoke).mockRejectedValue("délai dépassé");
    expect((await lireEntrees("https://absent.test")).joignable).toBe(false);
    definirMoteur("js");
  });
});
