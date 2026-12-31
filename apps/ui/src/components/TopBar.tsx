import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CurrentUser } from '../types';
import { LANGUAGES, LANGUAGE_LABELS, rememberLanguage } from '../i18n';
import { api } from '../api';
import { FeedbackModal } from './FeedbackModal';
import { tenantSlug } from '../tenant';

interface Props {
  user: CurrentUser;
  onSignOut: () => void;
  /** The hospital's registered name, so feedback inside a demo carries it. */
  hospitalName?: string | null;
}

export function TopBar({ user, onSignOut, hospitalName }: Props) {
  const { t, i18n } = useTranslation();
  // Feedback is offered while the installation still collects it; the server
  // refuses the submit in production mode, so the button hides itself rather
  // than promising something the funnel no longer answers.
  const [feedbackOn, setFeedbackOn] = useState(false);
  const [feedbackOpen, setFeedbackOpen] = useState(false);

  useEffect(() => {
    let live = true;
    api
      .funnel
      .status()
      .then((r) => live && setFeedbackOn(r.feedback))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);

  return (
    <header className="topbar">
      {/* No brand here on purpose: the sidebar owns it. Repeating the hospital
          name twice on one screen is noise, and the page's own heading is
          already one line below. */}
      <span className="spacer" />

      {tenantSlug && (
        <span className="chip demo-chip" title={t('funnel.demoWarning')}>
          {t('funnel.demoBadge')}
        </span>
      )}

      {feedbackOn && (
        <button
          type="button"
          className="ghost"
          onClick={() => setFeedbackOpen(true)}
          title={t('funnel.feedbackButton')}
        >
          {t('funnel.feedbackButton')}
        </button>
      )}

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

      <FeedbackModal
        open={feedbackOpen}
        onClose={() => setFeedbackOpen(false)}
        source="app"
        hospitalName={tenantSlug ? hospitalName : undefined}
      />
    </header>
  );
}
