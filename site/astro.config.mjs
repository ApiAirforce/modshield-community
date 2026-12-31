// @ts-check
import { defineConfig } from "astro/config";
import svelte from "@astrojs/svelte";
import sitemap from "@astrojs/sitemap";

// The canonical origin is read straight from the environment here (astro.config
// runs in Node, so `import.meta.env` isn't populated yet — src/consts.ts reads the
// same variable for the pages). Keep the fallback in sync with consts.ts.
const site = process.env.PUBLIC_SITE_DOMAIN?.trim() || "https://modshield.xyz";

// Locale set — MUST match src/i18n/config.ts (astro.config runs before the TS
// config can be imported, so the list lives in both places).
const locales = ["en", "de", "fr", "es", "pt", "tr", "ru", "zh", "ko", "ar"];

// Static output, zero JS by default — the whole point of Astro for a marketing
// site: best-in-class Core Web Vitals, which is SEO + conversion.
export default defineConfig({
  site,
  // `en` stays un-prefixed at `/`; every other locale is served under `/<code>/`.
  // Manual routing: we render localized pages ourselves from the message catalog,
  // so Astro just needs to know the locale set (for sitemap + currentLocale).
  i18n: {
    defaultLocale: "en",
    locales,
    routing: { prefixDefaultLocale: false, redirectToDefaultLocale: false },
  },
  integrations: [
    svelte(),
    sitemap({
      i18n: { defaultLocale: "en", locales: Object.fromEntries(locales.map((l) => [l, l])) },
    }),
  ],
});
