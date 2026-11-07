import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError, setToken } from '../api';
import type { Bootstrap, CurrentUser } from '../types';
import { LANGUAGES, rememberLanguage } from '../i18n';

interface Props {
  onSignedIn: (user: CurrentUser, boot: Bootstrap) => void;
}

const DEMO = [
  ['admin', 'admin-libre-2026', 'role.admin'],
  ['lit-manager', 'beds-libre-2026', 'role.bed_manager'],
  ['car-coord', 'coordinator-libre-2026', 'role.unit_coordinator'],
  ['viewer', 'viewer-libre-2026', 'role.viewer'],
] as const;

export function LoginPage({ onSignedIn }: Props) {
  const { t, i18n } = useTranslation();
  const [username, setUsername] = useState('');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const res = await api.login(username, password);
      setToken(res.token);
      const boot = await api.bootstrap();
      onSignedIn(res.user, boot);
    } catch (err) {
      setError(
        err instanceof ApiError
          ? err.code === 'locked'
            ? t('auth.locked')
            : t('auth.badCredentials')
          : String(err),
      );
      setToken(null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="login-wrap">
      <form className="login-card" onSubmit={submit}>
        <div className="row" style={{ justifyContent: 'space-between', marginBottom: '1rem' }}>
          <div>
            <h1>{t('app.title')}</h1>
            <div className="muted">{t('app.subtitle')}</div>
          </div>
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
                {l.toUpperCase()}
              </option>
            ))}
          </select>
        </div>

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
      </form>
    </div>
  );
}
