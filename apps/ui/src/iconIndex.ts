/**
 * Resolve band / profile-tag icons and localised labels from the bootstrap.
 *
 * The cockpit already loads `boot` (with `bands` and `profile_tags`), so we
 * build one lookup here and hand it to the tiles rather than scanning the arrays
 * per tile. Icons are the semantic keys the `Icon` component understands; labels
 * fall back across locales so a missing translation still shows something.
 */
import type { Bootstrap } from './types';

export interface IconIndex {
  bandIcon(code: string | null | undefined): string | undefined;
  bandLabel(code: string | null | undefined, lang: string): string | undefined;
  tagIcon(code: string): string | undefined;
  tagLabel(code: string, lang: string): string | undefined;
}

function pickLabel(labels: Record<string, string> | undefined, lang: string): string | undefined {
  if (!labels) return undefined;
  return labels[lang] ?? labels.fr ?? labels.en ?? labels.de ?? undefined;
}

export function buildIconIndex(boot: Bootstrap): IconIndex {
  const bands = new Map(boot.bands.map((b) => [b.code, b]));
  const tags = new Map(boot.profile_tags.map((t) => [t.code, t]));
  return {
    bandIcon: (code) => (code ? bands.get(code)?.icon : undefined),
    bandLabel: (code, lang) => {
      const b = code ? bands.get(code) : undefined;
      return b ? pickLabel(b.labels, lang) : undefined;
    },
    tagIcon: (code) => tags.get(code)?.icon,
    tagLabel: (code, lang) => {
      const t = tags.get(code);
      return t ? pickLabel(t.labels, lang) : undefined;
    },
  };
}
