/**
 * Saved views.
 *
 * A "view" is a named set of board filters. The live filter state lives in the
 * URL hash (so a view is bookmarkable and shareable, and survives a reload),
 * while *named* views are persisted to localStorage per workstation. Server-side
 * shared views can replace the localStorage layer later without touching the
 * filter model.
 */
export interface ViewFilters {
  unit?: string;
  band?: string;
  state?: string;
  specialty?: string;
  situation?: string;
  q?: string;
}

export interface SavedView {
  name: string;
  filters: ViewFilters;
}

import { storageKey } from './tenant';

const KEY = storageKey('pm.savedViews.v1');
const FILTER_KEYS: (keyof ViewFilters)[] = [
  'unit',
  'band',
  'state',
  'specialty',
  'situation',
  'q',
];

export function loadViews(): SavedView[] {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? (parsed as SavedView[]) : [];
  } catch {
    return [];
  }
}

export function persistViews(views: SavedView[]): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(views));
  } catch {
    /* storage disabled or full — a saved view is a convenience, not critical */
  }
}

/** Drop empty fields so the URL stays clean. */
export function filtersToParams(f: ViewFilters): Record<string, string> {
  const out: Record<string, string> = {};
  for (const k of FILTER_KEYS) {
    const v = f[k];
    if (v) out[k] = v;
  }
  return out;
}

export function paramsToFilters(p: URLSearchParams): ViewFilters {
  const f: ViewFilters = {};
  for (const k of FILTER_KEYS) {
    const v = p.get(k);
    if (v) f[k] = v;
  }
  return f;
}

export function isEmptyFilters(f: ViewFilters): boolean {
  return FILTER_KEYS.every((k) => !f[k]);
}

/** Order-independent equality, so a saved view matches however the fields were set. */
export function sameFilters(a: ViewFilters, b: ViewFilters): boolean {
  return FILTER_KEYS.every((k) => (a[k] ?? '') === (b[k] ?? ''));
}
