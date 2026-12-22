import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";

type Lu = { texte: string; octets: number[] };
const scan = vi.hoisted(() => ({ lu: null as null | ((lu: Lu) => unknown), fermer: null as null | (() => void) }));
const core = vi.hoisted(() => ({
  suivre: null as null | ((s: unknown) => void),
  fin: { resolve: () => {}, reject: (_: unknown) => {} },
  surAutorisation: vi.fn(),
  autoriserParQr: vi.fn(),
  annulerAutorisation: vi.fn(async () => {}),
}));
const ouvrir = vi.hoisted(() => vi.fn(async () => {}));
vi.mock("../../i18n", () => import("../../test/traductions"));
vi.mock("../../services/matrixCore", () => core);
vi.mock("../../utils/openExternal", () => ({ openExternalUrl: ouvrir }));
vi.mock("./ScannerQr", () => ({
  ScannerQr: ({ onLu, onFermer }: { onLu: (lu: Lu) => unknown; onFermer: () => void }) => {
    scan.lu = onLu;
    scan.fermer = onFermer;
    return <div id="scanner" />;
  },
}));

import { montage } from "../../test/interface";
import "../../test/traductions";
import { useAuthStore } from "../../stores/useAuthStore";
import { ConnecterOrdinateur } from "./ConnecterOrdinateur";

const vue = montage();
const fermer = vi.fn();
// Début du QR réellement affiché par l'ordinateur, puis des octets illisibles.
const QR = [...[..."IO_ELEMENT_MSC4388"].map((c) => c.charCodeAt(0)), 3, 0, 255, 254];
const texte = () => document.querySelector(".sion-ordi")?.textContent ?? "";
const cliquer = (nom: string) => act(async () => [...document.querySelectorAll<HTMLButtonElement>(".sion-ordi button")].find((b) => b.textContent === nom)!.click());
const etape = (s: unknown) => act(async () => core.suivre!(s));
/** Lecture acceptée : comme le vrai scanner, il se ferme ensuite. */
const scanner = () => act(async () => { if ((await scan.lu!({ texte: "", octets: QR })) === null) scan.fermer!(); });

beforeEach(() => {
  vi.clearAllMocks();
  core.surAutorisation.mockImplementation(async (f: (s: unknown) => void) => { core.suivre = f; return () => {}; });
  core.autoriserParQr.mockImplementation(() => new Promise<void>((resolve, reject) => { core.fin = { resolve, reject }; }));
  useAuthStore.setState({ credentials: { userId: "@lea:sion.test", displayName: "Léa", homeserverUrl: "https://sion.test", accessToken: "", deviceId: "D" } });
});

it("va du scan à l'ordinateur connecté, et ouvre la page une seule fois", async () => {
  await vue.render(<ConnecterOrdinateur onFermer={fermer} />);
  await scanner();
  expect(fermer).not.toHaveBeenCalled();
  expect(core.autoriserParQr).toHaveBeenCalledWith(QR);
  await etape({ type: "code", code: "07" });
  expect(texte()).toContain("07");
  expect(texte()).toContain("sion.test");
  await etape({ type: "page", url: "https://sion.test/accepter" });
  expect(ouvrir).toHaveBeenCalledTimes(1);
  expect(ouvrir).toHaveBeenCalledWith("https://sion.test/accepter");
  await etape({ type: "finalisation" });
  await etape({ type: "repos" });
  await act(async () => core.fin.resolve());
  expect(texte()).toContain("L'ordinateur est connecté");
});

it("refuse un QR code étranger sans rien demander au moteur", async () => {
  await vue.render(<ConnecterOrdinateur onFermer={fermer} />);
  expect(scan.lu!({ texte: "https://exemple.test", octets: [104, 116] })).toContain("n'est pas celui");
  expect(core.autoriserParQr).not.toHaveBeenCalled();
  await act(async () => scan.fermer!());
  expect(fermer).toHaveBeenCalledTimes(1);
});

it("explique un téléphone non vérifié et permet de recommencer", async () => {
  await vue.render(<ConnecterOrdinateur onFermer={fermer} />);
  await scanner();
  await act(async () => core.fin.reject("M_SION_QR_NON_VERIFIE cet appareil n'a pas les clés"));
  expect(texte()).toContain("n'est pas encore vérifié");
  expect(texte()).not.toContain("M_SION");
  await cliquer("Scanner à nouveau");
  expect(document.getElementById("scanner")).not.toBeNull();
  await act(async () => scan.fermer!());
  expect(fermer).toHaveBeenCalledTimes(1);
});

it("arrête l'échange quand on quitte l'écran", async () => {
  await vue.render(<ConnecterOrdinateur onFermer={fermer} />);
  await scanner();
  await cliquer("Annuler");
  expect(fermer).toHaveBeenCalledTimes(1);
  await vue.render(<div />);
  expect(core.annulerAutorisation).toHaveBeenCalledTimes(1);
});
