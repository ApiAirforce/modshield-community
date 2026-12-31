/**
 * Cheap gate: every locale code in i18n/config.ts has a locales/*.ts file,
 * and each non-English file is typed as `Copy` (full shape; TypeScript +
 * `astro build` catch missing keys). Fails the process with a non-zero exit
 * if anything is out of sync.
 */
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const configPath = join(root, "src/i18n/config.ts");
const localesDir = join(root, "src/i18n/locales");

if (!existsSync(configPath) || !existsSync(localesDir)) {
  console.error("check-i18n: missing i18n paths under site/src/i18n/");
  process.exit(1);
}

const configSrc = readFileSync(configPath, "utf8");
// Locale codes look like "en" | "de" | … in the config array.
const codes = [...new Set([...configSrc.matchAll(/["']([a-z]{2})["']/g)].map((m) => m[1]))];
if (!codes.includes("en")) {
  console.error("check-i18n: expected 'en' in i18n/config.ts");
  process.exit(1);
}

const files = readdirSync(localesDir).filter((f) => f.endsWith(".ts"));
const errors = [];

for (const code of codes) {
  const file = `${code}.ts`;
  if (!files.includes(file)) {
    errors.push(`locale file missing for code "${code}" (expected src/i18n/locales/${file})`);
  }
}

for (const file of files) {
  if (file === "en.ts") continue;
  const src = readFileSync(join(localesDir, file), "utf8");
  if (!/import\s+type\s*\{\s*Copy\s*\}/.test(src) && !/import\s*\{\s*type\s+Copy/.test(src)) {
    errors.push(`${file}: must import type { Copy } from "./en"`);
  }
  if (!/:\s*Copy\s*=/.test(src) && !/satisfies\s+Copy/.test(src)) {
    errors.push(`${file}: must annotate catalog as Copy (const copy: Copy = …)`);
  }
}

// ui.ts must re-export every locale present on disk (or config will silently fall back).
const uiPath = join(root, "src/i18n/ui.ts");
if (existsSync(uiPath)) {
  const ui = readFileSync(uiPath, "utf8");
  for (const code of codes) {
    if (code === "en") continue;
    if (!new RegExp(`\\b${code}\\b`).test(ui)) {
      errors.push(`ui.ts: locale "${code}" not referenced in catalog`);
    }
  }
}

if (errors.length) {
  console.error("check-i18n FAILED:\n" + errors.map((e) => `  - ${e}`).join("\n"));
  process.exit(1);
}

console.log(`check-i18n OK — ${codes.length} locales (${codes.join(", ")}), ${files.length} files`);
