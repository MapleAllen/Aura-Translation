import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import { svelteTesting } from "@testing-library/svelte/vite";

const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [
    tailwindcss(),
    sveltekit({
      // Tauri serves a static SPA, with no server-side rendering at runtime.
      adapter: adapter({
        fallback: "index.html",
        ...(process.env.AURA_DSH_BUILD === "1"
          ? { pages: "artifacts/dsh/web", assets: "artifacts/dsh/web" }
          : {}),
      }),
      preprocess: vitePreprocess(),
      files: { src: "ui" },
    }),
    svelteTesting(),
  ],
  resolve: {
    alias: { $lib: fileURLToPath(new URL("./ui/lib", import.meta.url)) },
    conditions: ["browser"],
  },
  build: {
    rolldownOptions: {
      // Svelte's from_html creates a lazy template factory. Only invoking the
      // result touches the DOM. Drop unused templates in disabled branches.
      treeshake: { manualPureFunctions: ["from_html"] },
    },
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./vitest.setup.ts"],
    include: ["ui/**/*.test.ts"],
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
