import { describe, expect, it } from "vitest";
import { lireConnexionQr } from "./connexionQr";

describe("connexionQr", () => {
  const connexion = { serveur: "https://matrix.sionchat.fr", utilisateur: "@flamme:sionchat.fr", jeton: "a+b/c=d&e" };

  it("lit le QR affiché par l'ordinateur, caractères spéciaux compris", () => {
    const texte = "sion://connexion?v=1&s=https%3A%2F%2Fmatrix.sionchat.fr&u=%40flamme%3Asionchat.fr&t=a%2Bb%2Fc%3Dd%26e";
    expect(lireConnexionQr(texte)).toEqual(connexion);
  });

  it("refuse ce qui n'est pas un QR de connexion Sion", () => {
    expect(lireConnexionQr("https://sionchat.fr")).toBeNull();
    expect(lireConnexionQr("MATRIX\u0002\u0000")).toBeNull();
    // Unknown version, missing token, server without a scheme.
    expect(lireConnexionQr("sion://connexion?v=2&s=https%3A%2F%2Fa.fr&t=x")).toBeNull();
    expect(lireConnexionQr("sion://connexion?v=1&s=https%3A%2F%2Fa.fr")).toBeNull();
    expect(lireConnexionQr("sion://connexion?v=1&s=a.fr&t=x")).toBeNull();
  });
});
