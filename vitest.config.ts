import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    include: ["src/**/*.test.{ts,tsx}"],
    // jsdom everywhere: some imported modules (zustand stores) touch
    // localStorage/navigator as soon as they are imported.
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    server: {
      deps: {
        // 0.4.0 imports one of its files without the `.js` extension
        // (`color_spec_2025.js`): Vite resolves it, the ESM loader of Node does
        // not. Transformed by Vite, as in the application.
        inline: ["@material/material-color-utilities"],
      },
    },
  },
});
