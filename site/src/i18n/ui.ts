/**
 * The message catalog: one entry per locale, each the full [`Copy`] shape. Every
 * locale file provides a complete object (untranslated ones re-export English),
 * so `t(lang)` is total — no per-key fallback needed at render time.
 */
import type { Copy } from "./locales/en";
import en, { WORKFLOW_EN, type Workflow } from "./locales/en";
import de from "./locales/de";
import fr from "./locales/fr";
import es from "./locales/es";
import pt from "./locales/pt";
import tr from "./locales/tr";
import ru from "./locales/ru";
import zh from "./locales/zh";
import ko from "./locales/ko";
import ar from "./locales/ar";

const CATALOG: Record<string, Copy> = { en, de, fr, es, pt, tr, ru, zh, ko, ar };

/** The copy for `lang`, falling back to English for an unknown code. */
export function t(lang: string): Copy {
  return CATALOG[lang] ?? en;
}

/** Landing illustration/preview copy for `lang`, falling back to English. */
export function tw(lang: string): Workflow {
  return t(lang).workflow ?? WORKFLOW_EN;
}

export type { Copy, Workflow };
