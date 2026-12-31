import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// https://vite.dev/config/
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
    },
  },
  server: {
    port: 5173,
    // Local bot dashboard (default prod-like port from config). Override with
    // VITE_DEV_API_PROXY if needed.
    proxy: {
      "/api": {
        target: process.env.VITE_DEV_API_PROXY || "http://127.0.0.1:8099",
        changeOrigin: true,
      },
      // OAuth redirects and static legacy assets while both UIs coexist.
      "/auth": {
        target: process.env.VITE_DEV_API_PROXY || "http://127.0.0.1:8099",
        changeOrigin: true,
      },
    },
  },
});
