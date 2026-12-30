/**
 * The feedback modal: a comment or an improvement request.
 *
 * One small form on the login screen and inside the demo app. The message is
 * the point; the email is optional and only used to reply. The category drives
 * how the admin triages it — a complaint and a feature request are different
 * work — so the choice is two explicit buttons, not a free-text field.
 *
 * The submit is refused by the server in production mode; the UI never renders
 * the button then (the caller checks `funnel-status` first), and a refusal
 * here is shown as an error rather than swallowed.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';

interface Props {
  open: boolean;
  onClose: () => void;
  /** Where the message came from: the login screen or a signed-in app. */
  source: 'login' | 'app';
  /** Pre-filled when the person is inside a hosted demo. */
  hospitalName?: string | null;
}

export function FeedbackModal({ open, onClose, source, hospitalName }: Props) {
  const { t } = useTranslation();
  const [category, setCategory] = useState<'comment' | 'improvement'>('comment');
  const [message, setMessage] = useState('');
  const [email, setEmail] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState(false);

  if (!open) return null;

  async function submit(e?: { preventDefault(): void }) {
    e?.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await api.funnel.feedback({
        category,
        message: message.trim(),
        email: email.trim() || undefined,
        hospital_name: hospitalName ?? undefined,
        source,
      });
      setDone(true);
      setMessage('');
      setEmail('');
    } catch (err) {
      setError(err instanceof ApiError ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label={t('funnel.feedbackTitle')} onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <strong>{t('funnel.feedbackTitle')}</strong>
          <button type="button" className="ghost" aria-label={t('funnel.close')} onClick={onClose}>
            ✕
          </button>
        </div>
        <div className="modal-body">
          {done ? (
            <p className="ok-text">{t('funnel.thanks')}</p>
          ) : (
            <form onSubmit={submit} className="feedback-form">
              <p className="muted">{t('funnel.feedbackIntro')}</p>

              <div className="feedback-cats" role="radiogroup" aria-label={t('funnel.category')}>
                <button
                  type="button"
                  role="radio"
                  aria-checked={category === 'comment'}
                  className={category === 'comment' ? 'active' : undefined}
                  onClick={() => setCategory('comment')}
                >
                  {t('funnel.catComment')}
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={category === 'improvement'}
                  className={category === 'improvement' ? 'active' : undefined}
                  onClick={() => setCategory('improvement')}
                >
                  {t('funnel.catImprovement')}
                </button>
              </div>

              <label htmlFor="fb-msg">{t('funnel.message')}</label>
              <textarea
                id="fb-msg"
                rows={5}
                required
                maxLength={2000}
                value={message}
                placeholder={t('funnel.messagePlaceholder')}
                onChange={(e) => setMessage(e.target.value)}
              />

              <label htmlFor="fb-email" style={{ marginTop: '0.6rem' }}>
                {t('funnel.yourEmail')} <span className="muted">({t('funnel.optional')})</span>
              </label>
              <input
                id="fb-email"
                type="email"
                value={email}
                placeholder={t('funnel.emailReplyHint')}
                onChange={(e) => setEmail(e.target.value)}
              />

              {error && (
                <p className="error-text" role="alert">
                  {error}
                </p>
              )}
            </form>
          )}
        </div>
        <div className="modal-foot">
          {done ? (
            <button type="button" className="primary" onClick={onClose}>
              {t('funnel.close')}
            </button>
          ) : (
            <button
              type="button"
              className="primary"
              disabled={busy || message.trim().length === 0}
              onClick={submit}
            >
              {busy ? t('funnel.sending') : t('funnel.send')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}
