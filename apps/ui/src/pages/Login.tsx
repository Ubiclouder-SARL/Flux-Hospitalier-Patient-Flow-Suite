import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError, setCsrf } from '../api';
import type { FunnelStatus } from '../api';
import type { Bootstrap, CurrentUser } from '../types';
import { LANGUAGES, LANGUAGE_LABELS, rememberLanguage } from '../i18n';
import { BrandMark } from '../components/BrandMark';
import { DemoRequestForm } from '../components/DemoRequestForm';
import { FeedbackModal } from '../components/FeedbackModal';
import { TrustStrip } from '../components/TrustStrip';
import { tenantSlug } from '../tenant';

interface Props {
  onSignedIn: (user: CurrentUser, boot: Bootstrap) => void;
}

const DEMO = [
  ['demo-admin', 'admin-libre-2026', 'role.admin'],
  ['demo-lit-manager', 'beds-libre-2026', 'role.bed_manager'],
  ['demo-car-coord', 'coordinator-libre-2026', 'role.unit_coordinator'],
  ['demo-viewer', 'viewer-libre-2026', 'role.viewer'],
] as const;

export function LoginPage({ onSignedIn }: Props) {
  const { t, i18n } = useTranslation();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [demoHint, setDemoHint] = useState(true);
  const [funnel, setFunnel] = useState<FunnelStatus | null>(null);
  const [mode, setMode] = useState<'login' | 'demo'>('login');
  const [feedbackOpen, setFeedbackOpen] = useState(false);

  // The seed decides whether this installation still advertises the demo
  // logins (`seed --no-demo-accounts`); this asks, and keeps the hint out of
  // the page when it says otherwise. A failed ask leaves the hint visible:
  // an old server without the endpoint behaved this way, and a network
  // hiccup is not a reason to hide the credentials a test installation still
  // needs. The accounts themselves are refused server-side either way — this
  // block is advertising, never the gate.
  useEffect(() => {
    let live = true;
    api
      .demoAccounts()
      .then((r) => live && setDemoHint(r.demo_accounts_enabled))
      .catch(() => {});
    // The funnel status decides what this installation offers on top of the
    // login form: the hosted-demo request and the feedback button. A refused
    // ask (production mode, old server) simply shows nothing extra.
    api
      .funnel
      .status()
      .then((r) => live && setFunnel(r))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, []);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const res = await api.login(username, password);
      // The session itself is now the browser's httpOnly cookie — unreadable by
      // script. What we keep is the CSRF token the server wants echoed back on
      // every write.
      setCsrf(res.csrf_token);
      const boot = await api.bootstrap();
      onSignedIn(res.user, boot);
    } catch (err) {
      // Each of these means something different and the person at the terminal
      // has to be able to tell them apart. Reporting everything as a bad
      // password sends someone whose password is fine — a throttled address, a
      // server that is down, a cable unplugged — off to reset a credential they
      // never got wrong, which is how a five-second problem turns into an hour.
      setError(
        err instanceof ApiError
          ? err.code === 'locked'
            ? t('auth.locked')
            : err.code === 'too_many_logins'
              ? t('auth.throttled')
              : err.status >= 500
                ? t('auth.serverError')
                : t('auth.badCredentials')
          : // fetch rejects with a TypeError when the request never made it:
            // no route, refused, offline, blocked. Nothing was answered, so
            // nothing was rejected — the credentials were never looked at.
            err instanceof TypeError
            ? t('auth.unreachable')
            : String(err),
      );
      setCsrf(null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="login-wrap">
      <form className="login-card" onSubmit={submit}>
        <div className="login-head">
          <BrandMark as="h1" size="lg" fallbackName={funnel?.hospital_name ?? undefined} />
          <select
            className="login-lang"
            value={i18n.language}
            aria-label={t('auth.language')}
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
        </div>

        {tenantSlug && (
          <p className="demo-warning">{t('funnel.demoWarning')}</p>
        )}

        {funnel?.demo_requests && (
          <div className="login-modes" role="tablist" aria-label={t('funnel.modesLabel')}>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'login'}
              className={mode === 'login' ? 'active' : undefined}
              onClick={() => setMode('login')}
            >
              {t('funnel.modeLogin')}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'demo'}
              className={mode === 'demo' ? 'active' : undefined}
              onClick={() => setMode('demo')}
            >
              {t('funnel.modeDemo')}
            </button>
          </div>
        )}

        {mode === 'demo' && funnel?.demo_requests ? (
          <DemoRequestForm locale={i18n.language} />
        ) : (
          <>
            <label htmlFor="u">{t('auth.username')}</label>
            <input
              id="u"
              value={username}
              autoComplete="username"
              onChange={(e) => setUsername(e.target.value)}
              autoFocus
            />

            <label htmlFor="p" style={{ marginTop: '0.7rem' }}>
              {t('auth.password')}
            </label>
            <input
              id="p"
              type="password"
              value={password}
              autoComplete="current-password"
              onChange={(e) => setPassword(e.target.value)}
            />

            {error && (
              <p className="error-text" role="alert" style={{ marginTop: '0.7rem' }}>
                {error}
              </p>
            )}

            <button className="primary" type="submit" disabled={busy || !username || !password} style={{ marginTop: '1rem', width: '100%' }}>
              {busy ? t('auth.signingIn') : t('auth.signIn')}
            </button>

            {demoHint && (
              <div className="demo-accounts">
                <div style={{ marginBottom: '0.4rem' }}>{t('auth.demoHint')}</div>
                {DEMO.map(([u, p, role]) => (
                  <div key={u}>
                    <code onClick={() => { setUsername(u); setPassword(p); }}>{u}</code> /{' '}
                    <code onClick={() => { setUsername(u); setPassword(p); }}>{p}</code>{' '}
                    <span className="muted">— {t(role)}</span>
                  </div>
                ))}
              </div>
            )}
          </>
        )}
      </form>

      {(funnel?.feedback || funnel?.demo_requests) && (
        <div className="login-after">
          {funnel?.feedback && (
            <button type="button" className="link-button" onClick={() => setFeedbackOpen(true)}>
              {t('funnel.feedbackButton')}
            </button>
          )}
          <TrustStrip compact />
        </div>
      )}

      <FeedbackModal
        open={feedbackOpen}
        onClose={() => setFeedbackOpen(false)}
        source="login"
        hospitalName={tenantSlug ? (funnel?.hospital_name ?? null) : undefined}
      />
    </div>
  );
}
