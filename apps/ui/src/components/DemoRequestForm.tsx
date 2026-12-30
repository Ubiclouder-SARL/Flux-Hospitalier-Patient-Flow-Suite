/**
 * The hosted-demo request form.
 *
 * A hospital types its name and a professional email; the server persists the
 * prospect, provisions an isolated demo database for it, generates one account
 * set per hospital and emails the credentials. Nothing about the credentials
 * is stored in the clear on the server, so the email is the only copy — and
 * the form says so.
 *
 * Free-mail domains are refused client-side with the server's own message as
 * the fallback: the blocklist lives server-side, but catching it here saves a
 * round trip for the person who typed `mon.nom@gmail.com` into a hospital
 * form.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import type { DemoRequestResult } from '../api';
import { TrustStrip } from './TrustStrip';

export function DemoRequestForm({ locale }: { locale: string }) {
  const { t } = useTranslation();
  const [hospital, setHospital] = useState('');
  const [email, setEmail] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<DemoRequestResult | null>(null);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const res = await api.funnel.requestDemo({
        hospital_name: hospital.trim(),
        email: email.trim(),
        locale,
      });
      setResult(res);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : t('auth.unreachable'));
    } finally {
      setBusy(false);
    }
  }

  if (result) {
    const expires = new Date(result.expires_at);
    return (
      <div className="demo-request-done">
        <p className="ok-text" role="status">
          {t('funnel.requestDone')}
        </p>
        <p>
          <a href={result.demo_url} target="_blank" rel="noopener noreferrer">
            {t('funnel.demoLink')}
          </a>
        </p>
        <p className="muted">
          {result.email_sent
            ? t('funnel.emailSent', { email })
            : t('funnel.emailFailed')}
        </p>
        <p className="muted">{t('funnel.expires', { date: expires.toLocaleDateString() })}</p>
        <p className="demo-warning">{t('funnel.demoWarning')}</p>
        <TrustStrip />
      </div>
    );
  }

  return (
    <form className="demo-request" onSubmit={submit}>
      <p className="muted">{t('funnel.demoIntro')}</p>

      <label htmlFor="dr-hospital">{t('funnel.hospitalName')}</label>
      <input
        id="dr-hospital"
        required
        minLength={2}
        maxLength={120}
        value={hospital}
        autoComplete="organization"
        onChange={(e) => setHospital(e.target.value)}
      />

      <label htmlFor="dr-email" style={{ marginTop: '0.6rem' }}>
        {t('funnel.email')}
      </label>
      <input
        id="dr-email"
        type="email"
        required
        value={email}
        autoComplete="email"
        onChange={(e) => setEmail(e.target.value)}
      />
      <p className="muted hint">{t('funnel.emailHint')}</p>

      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}

      <button
        className="primary"
        type="submit"
        disabled={busy || !hospital.trim() || !email.trim()}
        style={{ marginTop: '0.8rem', width: '100%' }}
      >
        {busy ? t('funnel.requesting') : t('funnel.request')}
      </button>

      <p className="demo-warning">{t('funnel.demoWarning')}</p>
      <TrustStrip />
    </form>
  );
}
