import { act } from "react";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../i18n", () => import("../../test/traductions"));
import { montage } from "../../test/interface";
import "../../test/traductions";
import { ImageCropper } from "./ImageCropper";

const vue = montage();
beforeEach(() => {
  vi.stubGlobal("Image", class {
    width = 520; height = 520; onload: (() => void) | null = null;
    set src(_: string) { queueMicrotask(() => this.onload?.()); }
  });
  URL.createObjectURL = () => "blob:x";
  URL.revokeObjectURL = () => {};
  Element.prototype.setPointerCapture = () => {};
  HTMLCanvasElement.prototype.getContext = (() => ({ clearRect() {}, drawImage() {} })) as never;
});

it("zoome avec deux doigts, dans les bornes, sans saut quand un doigt se lève", async () => {
  await vue.render(<ImageCropper file={new File([], "a.png")} onCancel={() => {}} onCropped={() => {}} />);
  await act(async () => {});
  const zone = vue.container.querySelector("canvas")!.parentElement!;
  const geste = (type: string, pointerId: number, clientX: number) => act(async () => {
    const e = new MouseEvent(type, { bubbles: true, clientX, clientY: 0 });
    Object.defineProperty(e, "pointerId", { value: pointerId });
    zone.dispatchEvent(e);
  });
  const zoom = () => Number(vue.container.querySelector<HTMLInputElement>('input[type="range"]')!.value);
  await geste("pointerdown", 1, -20);
  await geste("pointerdown", 2, 20);
  await geste("pointermove", 2, 60);
  expect(zoom()).toBeCloseTo(2);
  await geste("pointermove", 2, 900);
  expect(zoom()).toBe(5);
  await geste("pointermove", 2, 60);
  await geste("pointerup", 2, 60);
  await geste("pointermove", 1, 0);
  expect(zoom()).toBeCloseTo(2);
  await geste("pointerdown", 3, 80);
  await geste("pointermove", 3, 1);
  expect(zoom()).toBe(1);
});
