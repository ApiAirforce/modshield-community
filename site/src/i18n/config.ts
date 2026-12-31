/**
 * i18n configuration. The locale set mirrors the majors a Discord/Telegram
 * moderation audience actually spans (and matches the reach a comparable bot
 * ships). `en` is the default and lives un-prefixed at `/`; every other locale is
 * served under `/<code>/…`. Arabic is right-to-left — the layout flips on it.
 *
 * Keep this in sync with `astro.config.mjs` (the build can't import a .ts config
 * before it's compiled, so the list is duplicated there — one array, two homes).
 */
export type Dir = "ltr" | "rtl";

export interface Locale {
  /** BCP-47 code, also the URL segment and the `hreflang` value. */
  code: string;
  /** Endonym — the language's own name, shown in the switcher. */
  label: string;
  /** Flag emoji shown left of the label in the language switcher. */
  flag: string;
  /** Text direction; only Arabic is rtl today. */
  dir: Dir;
}

export const LOCALES: Locale[] = [
  { code: "en", label: "English", flag: "🇬🇧", dir: "ltr" },
  { code: "de", label: "Deutsch", flag: "🇩🇪", dir: "ltr" },
  { code: "fr", label: "Français", flag: "🇫🇷", dir: "ltr" },
  { code: "es", label: "Español", flag: "🇪🇸", dir: "ltr" },
  { code: "pt", label: "Português", flag: "🇧🇷", dir: "ltr" },
  { code: "tr", label: "Türkçe", flag: "🇹🇷", dir: "ltr" },
  { code: "ru", label: "Русский", flag: "🇷🇺", dir: "ltr" },
  { code: "zh", label: "中文", flag: "🇨🇳", dir: "ltr" },
  { code: "ko", label: "한국어", flag: "🇰🇷", dir: "ltr" },
  { code: "ar", label: "العربية", flag: "🇸🇦", dir: "rtl" },
];

export const DEFAULT_LOCALE = "en";

/** Every locale except the default — the set that gets a `/<code>/` prefix. */
export const NON_DEFAULT_LOCALES = LOCALES.filter((l) => l.code !== DEFAULT_LOCALE);

export const LOCALE_CODES = LOCALES.map((l) => l.code);

export function localeMeta(code: string): Locale {
  return LOCALES.find((l) => l.code === code) ?? LOCALES[0];
}

/** `/` for the default locale, `/de` (etc.) otherwise. Used for links + switcher. */
export function localeHref(code: string, path = ""): string {
  const clean = path.replace(/^\/+/, "");
  const prefix = code === DEFAULT_LOCALE ? "" : `/${code}`;
  return `${prefix}/${clean}`.replace(/\/+$/, "") || "/";
}
