/**
 * The hospital's own mark: logo, name, tagline.
 *
 * Shared between the login screen, the sidebar and the wall so a branded
 * install is branded at the door and not only once you are inside. All of
 * them render from the live branding store, so an admin's edit shows up
 * everywhere without a reload.
 *
 * The title element is a prop because the login screen owns the page's `<h1>`
 * while the sidebar and the top bar sit on pages that already have one. Two
 * `h1`s on a screen is a screen reader announcing the hospital twice.
 *
 * The class is `brandmark`, deliberately not `brand`: the app shell already
 * owns `.brand` as the coloured sidebar header, and two components writing
 * the same class is how one of them silently inherits the other's background.
 */
import { useTranslation } from 'react-i18next';
import { brandingName, brandingTagline, useBranding } from '../theme';

interface Props {
  /** Element used for the name. Defaults to `strong` for chrome contexts. */
  as?: 'h1' | 'strong' | 'span';
  /** Larger treatment for the login screen and the wall. */
  size?: 'sm' | 'md' | 'lg';
  /**
   * What to show when the admin has not set a display name. The sidebar
   * passes the hospital's registered name here; the login screen falls back
   * to the product title instead.
   */
  fallbackName?: string;
  fallbackTagline?: string;
}

/**
 * "Centre Hospitalier · Ménage — écran de service".
 *
 * The instance and the screen, on the one line under the product title.
 * Every board header wants the same shape and none of them wants to build
 * the separator by hand, which is how five screens end up with five
 * slightly different ones.
 */
export function instanceLine(hospital?: string | null, screen?: string): string {
  return [hospital, screen].filter((x): x is string => Boolean(x)).join(' · ');
}

/**
 * The mark an install carries before anybody uploads one.
 *
 * A bed, deliberately not a cross: this product does not do clinical
 * things, and a cross in the corner of a screen is a promise the app
 * spends its whole design refusing to make. Stroke rather than fill, and
 * `currentColor`, so the same glyph reads white on the sidebar's teal and
 * dark on the login card without a second asset.
 *
 * It is a fallback and not a placeholder: the moment an admin uploads a
 * logo the box takes the upload and this stops rendering.
 */
function DefaultMark() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round">
      {/* headboard, standing from the base to the top rail */}
      <path d="M3 19V5" />
      {/* the mattress, across the frame and rounding down at the foot */}
      <path d="M3 11h13a5 5 0 0 1 5 5v3" />
      {/* base */}
      <path d="M3 19h18" />
      {/* pillow */}
      <path d="M6.5 11V8.5h5V11" />
    </svg>
  );
}

export function BrandMark({
  as = 'strong',
  size = 'md',
  fallbackName,
  fallbackTagline,
}: Props) {
  const { t } = useTranslation();
  const b = useBranding();
  const Title = as;
  const hasLogo = Boolean(b?.logo);

  return (
    <div className={`brandmark brandmark-${size}`}>
      {/* The box is always laid out, logo or not, so the header does not jump
          when a hospital uploads one. It is hidden from assistive tech
          because the name sits right beside it and would be read twice.

          With no upload it is not left empty. An empty box read as a broken
          image, and a header with no mark in it reads as unfinished, which
          is what it looked like on every screen until the default went in. */}
      <span className={`brandmark-logo${hasLogo ? ' has-logo' : ''}`} aria-hidden="true">
        {!hasLogo && <DefaultMark />}
      </span>
      <div className="brandmark-text">
        <Title className="brandmark-name">
          {brandingName(b, fallbackName ?? t('app.title'))}
        </Title>
        <div className="brandmark-tag">
          {brandingTagline(b, fallbackTagline ?? t('app.subtitle'))}
        </div>
      </div>
    </div>
  );
}
