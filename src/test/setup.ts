import { vi } from "vitest";

// The real module loads its catalogs over HTTP. By default a test sees the
// keys; one that needs the real French texts mocks it with `./traductions`.
vi.mock("../i18n", () => ({ default: { t: (key: string) => key, language: "fr", changeLanguage: vi.fn() } }));

// Replaced by the version number when the application is built.
Object.assign(globalThis, { __APP_VERSION__: "0.0.0-test" });
