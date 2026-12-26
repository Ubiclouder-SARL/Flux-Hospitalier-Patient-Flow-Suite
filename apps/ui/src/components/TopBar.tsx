import { useTranslation } from 'react-i18next';
import type { CurrentUser } from '../types';
import { LANGUAGES, LANGUAGE_LABELS, rememberLanguage } from '../i18n';

interface Props {
  user: CurrentUser;
  onSignOut: () => void;
}

export function TopBar({ user, onSignOut }: Props) {
  const { t, i18n } = useTranslation();

  return (
    <header className="topbar">
      {/* No brand here on purpose: the sidebar owns it. Repeating the hospital
          name twice on one screen is noise, and the page's own heading is
          already one line below. */}
      <span className="spacer" />

      <label className="lang-picker" style={{ marginBottom: 0, display: 'flex', alignItems: 'center', gap: '0.4rem' }}>
        <span>{t('auth.language')}</span>
        <select
          value={i18n.language}
          style={{ width: 'auto' }}
          onChange={(e) => {
            void i18n.changeLanguage(e.target.value);
            rememberLanguage(e.target.value);
          }}
        >
          {LANGUAGES.map((l) => (
            <option key={l} value={l}>
              {LANGUAGE_LABELS[l]}
            </option>
          ))}
        </select>
      </label>

      <span className="chip">{t(`role.${user.role}`)}</span>
      <span className="user-name">{user.display_name}</span>
      <button onClick={onSignOut}>{t('auth.signOut')}</button>
    </header>
  );
}
