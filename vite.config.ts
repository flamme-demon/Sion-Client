import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  define: {
    __APP_VERSION__: JSON.stringify(process.env.npm_package_version || "0.0.0"),
  },
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 5174 } : undefined,
    watch: {
      // Do NOT include arbitrary user files (logs, notes, build artifacts)
      // in the watcher — any change on a non-module file Vite doesn't know
      // how to HMR will trigger a full page reload. In particular, saving
      // `*.log` files inside the project dir (e.g. from Kate while copying
      // debug output) was causing Sion to reload every Ctrl+S.
      ignored: [
        "**/src-tauri/**",
        "**/*.log",
        "**/logs/**",
        "**/dist/**",
        "**/.git/**",
        "**/build-scripts/**",
        "**/*.txt",
        "**/*.md",
        // A test is not a module of the interface: creating one triggered a full
        // reload, voice included.
        "**/*.test.{ts,tsx}",
        "**/*.spec.{ts,tsx}",
        "**/src/test/**",
        "**/vitest.config.*",
        "**/*.tsbuildinfo",
      ],
    },
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    target: "safari14",
    minify: !process.env.TAURI_ENV_DEBUG,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
  },
});
