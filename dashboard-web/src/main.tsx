import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import App from "./App.tsx";
import "./index.css";

// Shared theme engine (public/theme.js) — same localStorage key as site + classic.
function bootTheme() {
  try {
    const raw = localStorage.getItem("modshield_ui_theme");
    let id = "midnight";
    if (raw) {
      const s = JSON.parse(raw) as { presetId?: string };
      if (s?.presetId) id = s.presetId;
    }
    document.documentElement.dataset.theme = id;
  } catch {
    document.documentElement.dataset.theme = "midnight";
  }
  const run = () => {
    if (window.ModshieldTheme) window.ModshieldTheme.bootstrap();
  };
  if (window.ModshieldTheme) run();
  else {
    const s = document.createElement("script");
    s.src = "/theme.js";
    s.onload = run;
    document.head.appendChild(s);
  }
}
bootTheme();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
