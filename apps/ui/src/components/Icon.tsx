/**
 * Icon system.
 *
 * The backend ships *semantic* icon keys on `Band.icon` and `ProfileTag.icon`
 * (e.g. `wheelchair`, `candle`, `elder`). This module is the single place that
 * turns those keys into glyphs, so the tiles never hard-code a picture. Because
 * call sites pass the semantic key, we can retheme or swap the whole set here
 * without touching a single tile.
 *
 * Icons are drawn on a 24×24 grid with `stroke="currentColor"`, so they inherit
 * the surrounding text/colour and stay crisp at any size on a wall TV. An
 * unknown key falls back to a neutral dot so a newly-defined admin tag can never
 * break a tile.
 */
import type { ReactNode } from 'react';

// A reusable person silhouette; `non-scaling-stroke` keeps the line weight
// constant when the band icons are scaled to different heights.
const person = (
  <>
    <circle cx="12" cy="7" r="3.2" vectorEffect="non-scaling-stroke" />
    <path d="M5.5 21a6.5 6.5 0 0 1 13 0" vectorEffect="non-scaling-stroke" />
  </>
);
const cane = <path d="M18.6 10.5v10.5M18.6 10.5h-1.8" vectorEffect="non-scaling-stroke" />;
// Scale a person around the feet (12,21) so shorter bands read as younger.
const scaled = (s: number) => (
  <g transform={`translate(12 21) scale(${s}) translate(-12 -21)`}>{person}</g>
);

const ICONS: Record<string, ReactNode> = {
  // ---- age bands: a person growing in height, a cane for the oldest ----
  child: scaled(0.6),
  teen: scaled(0.76),
  young: scaled(0.9),
  adult: person,
  senior: (
    <>
      {person}
      {cane}
    </>
  ),
  elder: (
    <>
      {scaled(0.96)}
      {cane}
      <path d="M10.5 11.5q1.5 1 3 0" vectorEffect="non-scaling-stroke" />
    </>
  ),

  // ---- stay-profile tags ----
  clock: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 7v5l3 2" />
    </>
  ),
  'calendar-long': (
    <>
      <rect x="3" y="5" width="18" height="16" rx="2" />
      <path d="M3 10h18M8 3v4M16 3v4M8 14h8M8 17h5" />
    </>
  ),
  candle: (
    <>
      <path d="M12 3c1.6 1.6 1.6 3.2 0 4.8-1.6-1.6-1.6-3.2 0-4.8z" />
      <rect x="9" y="9" width="6" height="12" rx="1" />
      <path d="M12 9v-1" />
    </>
  ),
  shield: <path d="M12 3l7 3v5c0 4-3 7-7 8-4-1-7-4-7-8V6z" />,
  alert: (
    <>
      <path d="M12 3l10 18H2z" />
      <path d="M12 10v4M12 17h.01" />
    </>
  ),
  family: (
    <>
      <circle cx="7" cy="7" r="2.4" />
      <circle cx="17" cy="7" r="2.4" />
      <circle cx="12" cy="11" r="2" />
      <path d="M3 21v-2a4 4 0 0 1 8 0v2M13 21v-2a4 4 0 0 1 8 0v2M9 21v-1a3 3 0 0 1 6 0v1" />
    </>
  ),
  users: (
    <>
      <circle cx="9" cy="8" r="3" />
      <path d="M3 20a6 6 0 0 1 12 0" />
      <circle cx="17" cy="9" r="2.4" />
      <path d="M15 20a5 5 0 0 1 6-4.5" />
    </>
  ),
  walk: (
    <>
      <circle cx="13" cy="4.5" r="2" />
      <path d="M12 20l1.5-6-2.5-2 1-4 3 2 2.5.5M12 14l-2 6M9 8l-2 2" />
    </>
  ),
  wheelchair: (
    <>
      <circle cx="11" cy="4" r="2" />
      <path d="M11 7v5h5l2 5" />
      <circle cx="11" cy="17" r="4" />
      <path d="M17 17h3" />
    </>
  ),
  // A rollator: the person and the frame they lean on, both needed for the
  // icon to read as "walks with help" rather than just "walks".
  walker: (
    <>
      <circle cx="9" cy="4" r="2" />
      <path d="M9 7v4l-1.5 6" />
      <path d="M9 10.5h4.5M13.5 7.5V17M13.5 7.5H19" />
      <circle cx="14" cy="19" r="1.6" />
      <circle cx="18.5" cy="19" r="1.6" />
    </>
  ),
  // A trolley with someone lying on it, as opposed to the `bed` icon's
  // furniture: the wheels are what make it a transport surface.
  stretcher: (
    <>
      <circle cx="18" cy="8" r="2" />
      <path d="M2 12h20" />
      <path d="M5 12v3h13" />
      <circle cx="8" cy="18.5" r="1.8" />
      <circle cx="15" cy="18.5" r="1.8" />
    </>
  ),

  // ---- situation flags ----
  star: <path d="M12 3l2.7 5.8 6.3.6-4.8 4.2 1.4 6.2L12 16.9 6.4 20.4l1.4-6.2L3 9.4l6.3-.6z" />,
  lock: (
    <>
      <rect x="5" y="11" width="14" height="9" rx="2" />
      <path d="M8 11V8a4 4 0 0 1 8 0v3" />
    </>
  ),
  eye: (
    <>
      <path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z" />
      <circle cx="12" cy="12" r="3" />
    </>
  ),

  // ---- sex ----
  female: (
    <>
      <circle cx="12" cy="9" r="5" />
      <path d="M12 14v7M9 18h6" />
    </>
  ),
  male: (
    <>
      <circle cx="10" cy="14" r="5" />
      <path d="M14.5 9.5L21 3M15 3h6v6" />
    </>
  ),
  other: (
    <>
      <circle cx="12" cy="12" r="5" />
      <path d="M12 17v4M10 19h4M12 7l4-4M13 3h3v3" />
    </>
  ),

  // ---- ui ----
  plus: <path d="M12 5v14M5 12h14" />,
  search: (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="M15.5 15.5L21 21" />
    </>
  ),
  cog: (
    <>
      <circle cx="12" cy="12" r="3.2" />
      <path d="M12 3v2.6M12 18.4V21M3 12h2.6M18.4 12H21M5.6 5.6l1.9 1.9M16.5 16.5l1.9 1.9M18.4 5.6l-1.9 1.9M7.5 16.5l-1.9 1.9" />
    </>
  ),
  door: (
    <>
      <path d="M14 3H6v18h8" />
      <path d="M3 21h18" />
      <circle cx="11" cy="12" r="1" fill="currentColor" stroke="none" />
    </>
  ),
  'door-open': (
    <>
      <path d="M4 21V4h9" />
      <path d="M13 4l7 2.2V21" />
      <path d="M3 21h18" />
      <circle cx="11" cy="12" r="1" fill="currentColor" stroke="none" />
    </>
  ),

  // ---- modules ----
  bed: (
    <>
      <path d="M3 6v13" />
      <path d="M3 12h14a4 4 0 0 1 4 4v3" />
      <path d="M7 12V9h9v3" />
    </>
  ),
  meal: (
    <>
      <path d="M4 15a8 8 0 0 1 16 0" />
      <path d="M2 15h20" />
      <path d="M12 7V5" />
    </>
  ),
  transport: (
    <>
      <path d="M2 16V8h11v8" />
      <path d="M13 10h4l4 4v2" />
      <circle cx="7" cy="17.5" r="2" />
      <circle cx="17" cy="17.5" r="2" />
    </>
  ),
  service: (
    <>
      <path d="M4 17h16" />
      <path d="M6 17a6 6 0 0 1 12 0" />
      <path d="M12 11V9" />
      <circle cx="12" cy="7.5" r="1.3" />
    </>
  ),
  hygiene: (
    <>
      <path d="M11 3s5 5.5 5 9a5 5 0 0 1-10 0c0-3.5 5-9 5-9z" />
      <path d="M18.5 4l.7 1.6 1.6.7-1.6.7-.7 1.6-.7-1.6-1.6-.7 1.6-.7z" />
    </>
  ),
  asset: (
    <>
      <path d="M3 7.5l9-4 9 4v9l-9 4-9-4z" />
      <path d="M3 7.5l9 4 9-4" />
      <path d="M12 11.5v9" />
    </>
  ),
  visit: (
    <>
      <path d="M14 21V3H5v18" />
      <path d="M3 21h18" />
      <circle cx="18" cy="8" r="2" />
      <path d="M15.4 20a3 3 0 0 1 5.2 0" />
    </>
  ),
  save: (
    <>
      <path d="M5 3h11l3 3v15H5z" />
      <path d="M8 3v5h7M8 14h8v7H8z" />
    </>
  ),
  rotate: (
    <>
      <path d="M4 12a8 8 0 1 1 2.3 5.6" />
      <path d="M4 18v-4h4" />
    </>
  ),
  // Export and import read as one pair: the same tray, the arrow reversed.
  // Two unrelated shapes would make the two halves of the same operation
  // look like two unrelated operations.
  download: (
    <>
      <path d="M12 3v11" />
      <path d="M7.5 10.5L12 15l4.5-4.5" />
      <path d="M4 17v3h16v-3" />
    </>
  ),
  upload: (
    <>
      <path d="M12 15V4" />
      <path d="M7.5 8.5L12 4l4.5 4.5" />
      <path d="M4 17v3h16v-3" />
    </>
  ),
  close: <path d="M6 6l12 12M18 6L6 18" />,
  // The drawer handle. Three strokes on the same 24-grid and the same stroke
  // language as `close`, because they are the same control in two states and a
  // morph between unrelated shapes reads as a different button.
  menu: <path d="M4 7h16M4 12h16M4 17h16" />,
  // Expand/collapse affordances for the module worklists. Two keys rather than
  // one rotated glyph: a rotated stroke lands on fractional pixels and goes soft
  // at the small sizes these rows use, which matters on a wall TV.
  'chevron-down': <path d="M6 9l6 6 6-6" />,
  'chevron-right': <path d="M9 6l6 6-6 6" />,
  check: <path d="M5 13l4 4L19 7" />,
  warn: (
    <>
      <path d="M12 3l9.5 17H2.5z" />
      <path d="M12 10v4M12 17.5v.5" />
    </>
  ),
  dot: <circle cx="12" cy="12" r="4" fill="currentColor" stroke="none" />,
};

interface IconProps {
  /** Semantic key (band/tag/sex/situation/ui). Unknown keys render a neutral dot. */
  name: string;
  size?: number;
  className?: string;
  /** Accessible label; when absent the icon is hidden from assistive tech. */
  title?: string;
}

export function Icon({ name, size = 14, className = '', title }: IconProps) {
  const content = ICONS[name] ?? ICONS.dot;
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      className={`icon ${className}`.trim()}
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      role={title ? 'img' : undefined}
      aria-label={title}
      aria-hidden={title ? undefined : true}
    >
      {content}
    </svg>
  );
}

/** True if a glyph exists for the key (else the neutral dot is used). */
export function hasIcon(name: string): boolean {
  return name in ICONS;
}
