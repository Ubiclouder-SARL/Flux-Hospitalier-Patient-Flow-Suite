/**
 * Runtime theming.
 *
 * The stylesheet is entirely token-based, so applying a saved theme is a
 * `setProperty` on the root element and every component — including the wall
 * TVs — picks it up with no second code path to keep in sync.
 *
 * Loaded before authentication on purpose. The login screen belongs to the
 * hospital, and a grey login box on a branded install tells every visitor
 * that nobody finished setting things up.
 */
import { useEffect, useReducer } from 'react';
import type { Branding } from './types';

/**
 * Only values that are plainly a colour or an inline image pass through.
 *
 * These strings go straight into `setProperty` on the document root, and a
 * settings row is data, not code. Anything that is not recognisably a colour
 * is rejected rather than applied, because the failure mode of accepting it
 * is a stylesheet we cannot read.
 */
const COLOR_RE = /^(#[0-9a-fA-F]{3,8}|rgba?\([\d\s.,%]+\)|hsla?\([\d\s.,%deg]+\)|[a-zA-Z]+)$/;
const IMAGE_RE = /^data:image\/(png|jpeg|jpg|svg\+xml|webp|gif);base64,[A-Za-z0-9+/=]+$/;

/** `bed_free` -> `--bed-free`. */
const tokenName = (key: string) => `--${key.replace(/_/g, '-')}`;

/**
 * Mix a colour toward white.
 *
 * Each bed state has a strong colour and a pale background, and the admin
 * picks one. Without deriving the pale one, changing "Free bed" to pink
 * recolours the tile's border and leaves its background green — the picker
 * changes half a tile, which looks like a bug in the theme rather than a
 * choice. Deriving keeps the pair consistent from a single decision.
 */
function tint(hex: string, towardWhite: number): string | null {
  const m = /^#([0-9a-fA-F]{6})$/.exec(hex.trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  const mix = (c: number) => Math.round(c + (255 - c) * towardWhite);
  const r = mix((n >> 16) & 0xff);
  const g = mix((n >> 8) & 0xff);
  const b = mix(n & 0xff);
  return `#${((1 << 24) | (r << 16) | (g << 8) | b).toString(16).slice(1)}`;
}

/** Properties this module has written to the root element, so a reset can
 *  actually take them back. Without the record, clearing a theme leaves the
 *  old colours stuck on the document and "Reset" does nothing visible. */
const applied = new Set<string>();

/** The branding currently on screen, and who is rendering it.
 *
 *  A store rather than a prop because the login screen needs it before there
 *  is a session to hang props off, and the admin preview needs to push into
 *  it from a sibling. Threading it through App would mean every component in
 *  between carries a value it does not use.
 */
let current: Branding | null = null;
const listeners = new Set<() => void>();

export function useBranding(): Branding | null {
  const [, bump] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    listeners.add(bump);
    return () => {
      listeners.delete(bump);
    };
  }, [bump]);
  return current;
}

export function getBranding(): Branding | null {
  return current;
}

/**
 * Put a theme on screen.
 *
 * `force` bypasses the version check. The admin preview needs it: every edit
 * carries the still-unsaved document's version, so a guard on that number
 * would let the first edit through and silently drop the second. That is the
 * kind of bug that reads as "the theme editor is flaky" rather than what it
 * is — a cache key that never changes.
 */
export function applyBranding(b: Branding | null | undefined, force = false): void {
  if (!b) return;
  if (!force && applied.size > 0 && b.version === current?.version) return;

  current = b;
  listeners.forEach((f) => f());

  const root = document.documentElement;
  const colors = b.colors ?? {};

  // Drop anything from a previous pass that this theme does not set, so
  // removing a colour really removes it. Collected first: mutating a Set
  // while iterating it is legal in JS but hard to reason about, and this is
  // the one place where getting it wrong leaves a colour stuck on screen.
  const stale = [...applied].filter((key) => !(key in colors));
  for (const key of stale) {
    root.style.removeProperty(tokenName(key));
    applied.delete(key);
  }

  const set = (key: string, value: string) => {
    root.style.setProperty(tokenName(key), value);
    applied.add(key);
  };

  for (const [key, raw] of Object.entries(colors)) {
    const value = (raw ?? '').trim();
    if (!COLOR_RE.test(value)) continue;
    set(key, value);

    // Derive the pale partner for a bed colour, but never over an explicit
    // choice for it.
    if (/^bed_/.test(key) && !key.endsWith('_bg') && !colors[`${key}_bg`]) {
      const pale = tint(value, 0.85);
      if (pale) set(`${key}_bg`, pale);
    }
  }

  // A logo is applied as a background image on the brand mark rather than an
  // <img> swap, so the element keeps its layout box whether or not a logo
  // exists and the header never jumps when one loads.
  if (b.logo && IMAGE_RE.test(b.logo)) {
    root.style.setProperty('--brand-logo', `url("${b.logo}")`);
  } else {
    root.style.removeProperty('--brand-logo');
  }

  // The name and tagline are read by the shell through `useBranding` rather
  // than stuffed into CSS, because they are text and belong in the DOM.
  if (b.name_override?.trim()) {
    document.title = `${b.name_override.trim()} — Patient Management`;
  }
}

export function brandingName(b: Branding | null | undefined, fallback: string): string {
  return b?.name_override?.trim() || fallback;
}

export function brandingTagline(b: Branding | null | undefined, fallback: string): string {
  return b?.tagline_override?.trim() || fallback;
}

/**
 * Fetch and apply the public branding.
 *
 * Never throws: a hospital with a broken branding row should still get the
 * default theme and a working app, not a white screen. The failure is
 * logged because an admin who saved a theme that never appeared needs to be
 * able to find out why.
 */
export async function loadBranding(fetcher: () => Promise<Branding>): Promise<Branding | null> {
  try {
    const b = await fetcher();
    applyBranding(b);
    return b;
  } catch (e) {
    console.warn('branding could not be loaded, using defaults', e);
    return null;
  }
}

/** Take the applied theme off the document (admin reset). */
export function clearBranding(): void {
  const root = document.documentElement;
  for (const key of applied) root.style.removeProperty(tokenName(key));
  applied.clear();
  root.style.removeProperty('--brand-logo');
  current = null;
  listeners.forEach((f) => f());
}
