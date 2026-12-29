import { describe, expect, it } from "vitest";
import { attribuer, espaceSuggere, tokenEmis, trier } from "./invitationsEmises";

describe("invitations émises", () => {
  it("lit le token généré par le robot, en texte comme en HTML", () => {
    expect(tokenEmis("New registration token issued: `r10tL4u3PLUsmZQd`. Expires after 1 uses.")).toBe("r10tL4u3PLUsmZQd");
    expect(tokenEmis("<p>New registration token issued: <code>yRxjBs3nJegeaXFy</code>.</p>")).toBe("yRxjBs3nJegeaXFy");
    expect(tokenEmis("Registration is disabled on this server")).toBeNull();
  });

  it("révoque l'échue encore listée et oublie celle qui a disparu", () => {
    const liste = [
      { token: "echue", expire: 100 },
      { token: "valable", expire: 300 },
      { token: "utilisee", expire: 100 },
    ];
    const { gardees, dues } = trier(liste, ["echue", "valable"], 200);
    expect(dues).toEqual(["echue"]);
    expect(gardees.map((e) => e.token)).toEqual(["echue", "valable"]);
  });

  it("garde une invitation pour un espace utilisée, la propose puis l'attribue", () => {
    const liste = [
      { token: "jeux", expire: 1000, espace: "!jeux:s" },
      { token: "revoquee", expire: 100, espace: "!vieux:s" },
      { token: "sans", expire: 1000 },
      { token: "musique", expire: 1000, espace: "!musique:s" },
    ];
    const premier = trier(liste, ["musique"], 200);
    expect(premier.dues).toEqual([]);
    expect(premier.gardees.map((e) => e.token)).toEqual(["jeux", "musique"]);
    expect(premier.gardees[0].utilisee).toBe(200);
    const second = trier(premier.gardees, [], 500).gardees;
    expect(second.map((e) => e.utilisee)).toEqual([200, 500]);
    expect(espaceSuggere(["!jeux:s", "!musique:s"], second)).toBe("!musique:s");
    expect(espaceSuggere(["!jeux:s"], second)).toBe("!jeux:s");
    const attribuee = attribuer(second, "!musique:s", "@lea:s")!;
    expect(attribuer(attribuee, "!musique:s", "@paul:s")).toBeNull();
    expect(espaceSuggere(["!jeux:s", "!musique:s"], attribuee)).toBe("!jeux:s");
    expect(trier(attribuee, [], 500 + 31 * 86_400).gardees).toEqual([]);
  });
});
