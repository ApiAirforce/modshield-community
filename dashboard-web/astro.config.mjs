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

export default defineConfig({
  output: "static",
  integrations: [svelte()],
  server: { port: 5173 },
  build: { assets: "assets" },
  vite: {
    plugins: [tailwind(), { name: "dashboard-routes", configureServer: dashboardRoutes, configurePreviewServer: dashboardRoutes }],
    server: { proxy },
    preview: { proxy },
    define: { "import.meta.env.VITE_API_BASE": JSON.stringify(process.env.VITE_API_BASE ?? "") },
  },
});
