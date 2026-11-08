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
          because the name sits right beside it and would be read twice. */}
      <span className={`brandmark-logo${hasLogo ? ' has-logo' : ''}`} aria-hidden="true" />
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
