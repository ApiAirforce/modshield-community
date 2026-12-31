# ModShield dashboard

Astro produces the static entry document. Svelte 5 renders authenticated views and loads them as needed. The Rust service owns sessions, permissions and the API. The operator console and analytics use separate bundles.

## Local development

Use Node.js 24 and npm from this directory.

```bash
npm ci
npm run dev
```

Open [the local dashboard](http://127.0.0.1:5173). By default Astro proxies /api, /auth and /legacy to the local bot at http://127.0.0.1:8099. Set `VITE_DEV_API_PROXY` to change this during development. Leave `VITE_API_BASE` empty for same-origin requests. Its value appears in the browser bundle.

## Verification

```bash
npm run check
npm test
npm run build
npm run test:axum
CHROMEBIN=/path/to/chromium npm run test:browser
```

The Axum test loads nested dashboard pages and checks that every generated script, stylesheet and icon in the entry document is served with the right bytes and MIME type. The browser test uses a local Chromium executable and synthetic data. It intercepts all requests. No bot token, accounts or network services are required. The test runs against the built files and covers login, direct links, permissions, ticket settings, mobile navigation, the operator console and logout.

## Serving the dashboard

Start the bot from the repository root with `DASHBOARD_UI=next`. It serves `dashboard-web/dist` directly. Set `DASHBOARD_NEXT_DIR` to override that location. Keep the existing `/api/*` and OAuth handlers ahead of the HTML fallback. The generated JavaScript and CSS live in `/assets/`. The standalone classic dashboard remains available under `/legacy`.
