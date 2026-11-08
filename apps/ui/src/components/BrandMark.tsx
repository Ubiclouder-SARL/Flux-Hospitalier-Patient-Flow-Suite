/**
 * The hospital's own mark: logo, name, tagline.
 *
 * Shared between the login screen and the top bar so a branded install is
 * branded at the door, not only once you are inside. Both render it from the
 * live branding store, so an admin's edit shows up here without a reload.
 *
 * The title element is a prop because the login screen owns the page's `<h1>`
 * while the top bar is a banner on a page that already has one. Two `h1`s on
 * a screen is a screen reader announcing the hospital twice.
 */
import { useTranslation } from 'react-i18next';
import { brandingName, brandingTagline, useBranding } from '../theme';

interface Props {
  /** Element used for the name. Defaults to `strong` for the top bar. */
  as?: 'h1' | 'strong';
}

export function BrandMark({ as = 'strong' }: Props) {
  const { t } = useTranslation();
  const b = useBranding();
  const Title = as;
  const hasLogo = Boolean(b?.logo);

  return (
    <div className="brand">
      {/* The box is always there so the layout does not jump when a logo
          arrives, and it is hidden from assistive tech because the name sits
          right next to it and would be read twice. */}
      <span className={`brand-logo${hasLogo ? ' has-logo' : ''}`} aria-hidden="true" />
      <div className="brand-text">
        <Title>{brandingName(b, t('app.title'))}</Title>
        <div className="muted">{brandingTagline(b, t('app.subtitle'))}</div>
      </div>
    </div>
  );
}
