/**
 * Branding.
 *
 * Every edit applies live. A theme you cannot see before saving is a theme
 * you are guessing at, and colour is exactly the thing people change their
 * mind about once they see it against their own beds.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { applyBranding } from '../../theme';
import type { Bootstrap, Branding } from '../../types';

/**
 * The tokens worth exposing.
 *
 * Not all of them: `--radius` and `--gap` are layout, not brand, and a ward
 * that can set them produces screens that overlap in ways nobody tested.
 * These are the ones a hospital actually has opinions about.
 */
const BRAND_TOKENS: { key: string; label: string; fallback: string }[] = [
  { key: 'accent', label: 'Accent', fallback: '#0f766e' },
  { key: 'accent_contrast', label: 'Accent text', fallback: '#ffffff' },
  { key: 'bed_free', label: 'Free bed', fallback: '#16a34a' },
  { key: 'bed_occupied', label: 'Occupied bed', fallback: '#dc2626' },
  { key: 'bed_reserved', label: 'Reserved bed', fallback: '#2563eb' },
  { key: 'bed_cleaning', label: 'Cleaning bed', fallback: '#d97706' },
  { key: 'bed_blocked', label: 'Blocked bed', fallback: '#64748b' },
  { key: 'bed_buffered', label: 'Held bed', fallback: '#7c3aed' },
  { key: 'severity_block', label: 'Block alert', fallback: '#dc2626' },
  { key: 'severity_warn', label: 'Warning alert', fallback: '#d97706' },
];

/** Matches the server's ceiling; checked here so the failure comes before
 *  the upload rather than after a save that had to reject it. */
const MAX_LOGO_BYTES = 512 * 1024;

export function BrandingTab({ boot }: { boot: Bootstrap }) {
  const { t } = useTranslation();
  const [branding, setBranding] = useState<Branding | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    setBusy(true);
    try {
      setBranding(await api.admin.getBranding());
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const b: Branding = branding ?? { colors: {}, version: 0 };

  /**
   * Applied with `force`: this document is unsaved, so its version number is
   * the same on every edit and a version check would drop everything after
   * the first one.
   */
  function patch(next: Partial<Branding>) {
    const merged = { ...b, ...next };
    setBranding(merged);
    applyBranding(merged, true);
    setSaved(false);
  }

  function setColor(key: string, value: string) {
    patch({ colors: { ...b.colors, [key]: value } });
  }

  function clearColor(key: string) {
    const rest = { ...b.colors };
    delete rest[key];
    patch({ colors: rest });
  }

  async function onLogo(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    if (file.size > MAX_LOGO_BYTES) {
      setError(t('admin.branding.logoTooBig'));
      return;
    }
    const reader = new FileReader();
    reader.onload = () => patch({ logo: String(reader.result) });
    reader.onerror = () => setError(t('admin.branding.logoReadFailed'));
    reader.readAsDataURL(file);
  }

  async function save() {
    setError(null);
    setBusy(true);
    try {
      const next = await api.admin.setBranding(b);
      setBranding(next);
      applyBranding(next);
      setSaved(true);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  function reset() {
    patch({ name_override: null, tagline_override: null, logo: null, colors: {} });
  }

  return (
    <div className="card">
      <p className="muted">{t('admin.branding.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {saved && <p className="ok-text">{t('admin.branding.saved')}</p>}
      {!branding && busy && <p className="muted">{t('common.loading')}</p>}

      <div className="form-grid">
        <div className="filter-group">
          <label htmlFor="br-name">{t('admin.branding.name')}</label>
          <input
            id="br-name"
            type="text"
            value={b.name_override ?? ''}
            placeholder={boot.hospital?.name ?? ''}
            onChange={(e) => patch({ name_override: e.target.value || null })}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="br-tagline">{t('admin.branding.tagline')}</label>
          <input
            id="br-tagline"
            type="text"
            value={b.tagline_override ?? ''}
            onChange={(e) => patch({ tagline_override: e.target.value || null })}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="br-logo">{t('admin.branding.logo')}</label>
          <input id="br-logo" type="file" accept="image/*" onChange={(e) => void onLogo(e)} />
        </div>
      </div>

      {b.logo && (
        <div className="brand-logo-preview">
          <img src={b.logo} alt={t('admin.branding.logo')} />
        </div>
      )}

      <h3>{t('admin.branding.colours')}</h3>
      <div className="colour-grid">
        {BRAND_TOKENS.map((tok) => (
          <div key={tok.key} className="colour-cell">
            <input
              type="color"
              aria-label={tok.label}
              value={b.colors[tok.key] || tok.fallback}
              onChange={(e) => setColor(tok.key, e.target.value)}
            />
            <div className="colour-meta">
              <span className="colour-label">{tok.label}</span>
              <code className="colour-value">{b.colors[tok.key] || tok.fallback}</code>
            </div>
            {b.colors[tok.key] && (
              <button
                type="button"
                className="ghost small"
                title={t('admin.branding.revertToken')}
                onClick={() => clearColor(tok.key)}
              >
                ×
              </button>
            )}
          </div>
        ))}
      </div>

      <div className="controls">
        <button className="primary" disabled={busy} onClick={() => void save()}>
          {t('common.save')}
        </button>
        <button disabled={busy} onClick={reset}>
          {t('admin.branding.reset')}
        </button>
      </div>
      <p className="muted">{t('admin.branding.livePreview')}</p>
    </div>
  );
}
