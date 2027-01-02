import { createHash } from "node:crypto";
import { readFile, writeFile } from "node:fs/promises";
import { defineConfig } from "astro/config";
import svelte from "@astrojs/svelte";
import tailwind from "@tailwindcss/vite";

const backend = process.env.VITE_DEV_API_PROXY || "http://127.0.0.1:8099";
const proxy = Object.fromEntries(
  ["/api", "/auth", "/legacy"].map((path) => [path, { target: backend, changeOrigin: true }]),
);

// Match Axum's dashboard fallback locally without rewriting static files or API calls.
function dashboardRoutes(server) {
  server.middlewares.use((req, _res, next) => {
    if (req.method === "GET" && req.headers.accept?.includes("text/html") &&
        /^\/(?:account|admin|alerts|teams|servers)(?:[/?]|$)/.test(req.url)) {
      req.url = "/";
    }
    next();
  });
}

// The bot answers /theme.js with its own copy, which can be older than this build. The page loads
// this file instead, so both always come from the same dist. index.astro builds the same name.
const themeAsset = {
  name: "theme-asset",
  hooks: {
    "astro:build:done": async ({ dir }) => {
      const theme = await readFile("public/theme.js");
      const hash = createHash("sha256").update(theme).digest("hex").slice(0, 16);
      await writeFile(new URL(`assets/theme-${hash}.js`, dir), theme);
    },
  },
};

export default defineConfig({
  output: "static",
  integrations: [svelte(), themeAsset],
  server: { port: 5173 },
  build: { assets: "assets" },
  vite: {
    plugins: [tailwind(), { name: "dashboard-routes", configureServer: dashboardRoutes, configurePreviewServer: dashboardRoutes }],
    server: { proxy },
    preview: { proxy },
    define: { "import.meta.env.VITE_API_BASE": JSON.stringify(process.env.VITE_API_BASE ?? "") },
  },
});
