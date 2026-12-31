# dashboard-web — ModShield React dashboard

React frontend for the ModShield dashboard.

## Stack

- Vite + React 19 + TypeScript
- Tailwind CSS v4 (`@tailwindcss/vite`)
- shadcn-style components (`src/components/ui/*`, `components.json`)

## Dev

```bash
cd dashboard-web
npm ci
npm run dev
```

Vite serves on http://127.0.0.1:5173 and proxies `/api` (and `/auth`) to the
local bot default `http://127.0.0.1:8099`. Override:

```bash
# PowerShell
$env:VITE_DEV_API_PROXY="http://127.0.0.1:8100"; npm run dev
```

## Build

```bash
npm run build   # → dist/
npm run preview
```

Production should serve `dist/` same-origin with the bot API (or reverse-proxy
`/api` to the bot). Set `VITE_API_BASE=""` (default) for same-origin.
