import { montage } from "../../test/interface";
import { expect, it } from "vitest";
import { Bulle } from "./Bulle";

const vue = montage();

it("rend un contenant arrondi avec la balise demandée", async () => {
  await vue.render(<Bulle as="nav" aria-label="Salons">Contenu</Bulle>);
  const container = vue.container;
  expect(container.firstElementChild?.tagName).toBe("NAV");
  expect(container.firstElementChild?.classList.contains("sion-bulle")).toBe(true);
  expect(container.firstElementChild?.getAttribute("aria-label")).toBe("Salons");
  expect((container.firstElementChild as HTMLElement).style.isolation).toBe("isolate");
  await vue.render(<Bulle>Contenu</Bulle>);
  expect(container.firstElementChild?.tagName).toBe("SECTION");
});
