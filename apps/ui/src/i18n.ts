/**
 * The UI locales.
 *
 * French is the default because the target wards are francophone. Each locale
 * lives in its own file under `src/locales/`, typed against the shape of the
 * French one. Adding a language is therefore two edits, neither of them large:
 * drop in `src/locales/<code>.ts`, and add the code to `LANGUAGES` below. The
 * selector in the top bar and on the login screen both render from
 * `LANGUAGES`, so they pick it up without being touched.
 *
 * The `rules.*` keys mirror the `i18n_key` values emitted by pm-core's policy
 * engine. The backend never sends human text for a check — only the key and its
 * parameters — so the same rule reads correctly in whichever language the
 * screen is in.
 */
import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import fr from './locales/fr';
import en from './locales/en';
import de from './locales/de';
import es from './locales/es';
import it from './locales/it';
import nl from './locales/nl';
import pl from './locales/pl';

export const LANGUAGES = ['fr', 'en', 'de', 'es', 'it', 'nl', 'pl'] as const;
export type Language = (typeof LANGUAGES)[number];

/**
 * Each language labelled in its own language.
 *
 * A selector that lists the languages in the *current* language fails exactly
 * when it is needed: someone who cannot read the surrounding UI well enough to
 * want to switch out of it is the person least able to recognise « Espagnol »
 * or "Pools". Endonyms remove that dependency — « Polski » is readable to a
 * Pole whatever the screen is otherwise showing.
 *
 * Deliberately not translated: these strings are the same in every locale.
 */
export const LANGUAGE_LABELS: Record<Language, string> = {
  fr: 'Français',
  en: 'English',
  de: 'Deutsch',
  es: 'Español',
  it: 'Italiano',
  nl: 'Nederlands',
  pl: 'Polski',
};

import { storageKey } from './tenant';

const LOCALE_KEY = storageKey('pm.lang');

export function storedLanguage(): Language {
  const raw = localStorage.getItem(LOCALE_KEY);
  return (LANGUAGES as readonly string[]).includes(raw ?? '') ? (raw as Language) : 'fr';
}

export function rememberLanguage(lang: string) {
  localStorage.setItem(LOCALE_KEY, lang);
}

void i18n.use(initReactI18next).init({
  resources: { fr, en, de, es, it, nl, pl },
  lng: storedLanguage(),
  fallbackLng: 'fr',
  interpolation: { escapeValue: false },
  returnNull: false,
});

// Keep `<html lang>` and the browser tab honest. Without this the attribute
// stays on whatever it was at first paint while the visible content switches, so
// a screen reader reads an entire English screen with French phonemes — the text
// looks perfectly translated to anyone who can see it, and is nonsense to
// everyone else. The tab caption has the same problem in a form everyone can
// see: seven languages in the app, one hardcoded French string in index.html,
// so a Pole who switches the interface still finds French in the tab they came
// back to from another window. Nothing in the UI reveals either of these, which
// is exactly why they have to be wired here rather than noticed later.
const applyDocumentLanguage = (lng: string) => {
  const code = lng.split('-')[0];
  document.documentElement.lang = code;
  // Brand plus descriptor, not the brand alone. A ward admin keeps several of
  // these tabs open beside their own tools; "Flux Hospitalier" on its own says
  // nothing about which of their systems it is, and the descriptor is what
  // carries that. Mirrors the static <title> in index.html.
  document.title = `${i18n.t('app.title')} — ${i18n.t('app.subtitle')}`;
};
applyDocumentLanguage(i18n.resolvedLanguage || i18n.language);
i18n.on('languageChanged', applyDocumentLanguage);

export default i18n;
