/**
 * Prospects & feedback — the funnel's admin half.
 *
 * Two lists over the registry database: the hospitals that asked for a demo
 * and what became of each of them, and the comments/improvement requests
 * that arrived from the login screen or the demo apps. Statuses move a prospect
 * through the sales funnel and a feedback item through the backlog; both are
 * exportable as CSV so the work can leave this screen.
 *
 * The generated demo credentials are deliberately absent: they are never
 * stored on the server, so an export cannot leak them. The prospect's own
 * email is the only contact channel recorded here.
 *
 * Everything refuses in production mode — the server blocks these endpoints
 * once the one-way marker is set, and this tab simply shows the error rather
 * than pretending the list is empty.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import type { FeedbackItem, Prospect } from '../../api';

const PROSPECT_STATUSES = [
  'new',
  'qualified',
  'provisioned',
  'emailed',
  'contacted',
  'converted',
  'declined',
  'expired',
] as const;

const FEEDBACK_STATUSES = ['new', 'reviewed', 'planned', 'done', 'archived'] as const;

function fmtDate(iso: string | null): string {
  if (!iso) return '—';
  try {
    return new Date(iso).toLocaleDateString();
  } catch {
    return iso;
  }
}

export function ProspectsTab() {
  const { t } = useTranslation();
  const [sub, setSub] = useState<'prospects' | 'feedback'>('prospects');
  const [prospects, setProspects] = useState<Prospect[] | null>(null);
  const [feedback, setFeedback] = useState<FeedbackItem[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const reload = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      const [p, f] = await Promise.all([api.funnel.prospects(), api.funnel.feedbackList()]);
      setProspects(p);
      setFeedback(f);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  async function changeProspectStatus(p: Prospect, status: string) {
    setError(null);
    try {
      await api.funnel.setProspectStatus(p.id, status, p.notes ?? undefined);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function changeFeedbackStatus(f: FeedbackItem, status: string) {
    setError(null);
    try {
      await api.funnel.setFeedbackStatus(f.id, status, f.note ?? undefined);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function resendProspectEmail(p: Prospect) {
    setError(null);
    try {
      const res = await api.funnel.resendProspectEmail(p.id);
      if (!res.email_sent) {
        setError(res.error ?? t('admin.prospects.emailError'));
      }
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function saveProspectNotes(p: Prospect, notes: string) {
    setError(null);
    try {
      await api.funnel.setProspectStatus(p.id, p.status, notes);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <section>
      <p className="muted">{t('admin.prospects.intro')}</p>

      <div className="tabs" style={{ marginBottom: '0.8rem' }}>
        <button
          className={sub === 'prospects' ? 'active' : undefined}
          onClick={() => setSub('prospects')}
        >
          {t('admin.prospects.prospectsTitle')}
          {prospects ? ` (${prospects.length})` : ''}
        </button>
        <button
          className={sub === 'feedback' ? 'active' : undefined}
          onClick={() => setSub('feedback')}
        >
          {t('admin.prospects.feedbackTitle')}
          {feedback ? ` (${feedback.length})` : ''}
        </button>
        <a
          className="ghost"
          style={{ marginLeft: 'auto', alignSelf: 'center' }}
          href={sub === 'prospects' ? api.funnel.prospectCsvUrl() : api.funnel.feedbackCsvUrl()}
          target="_blank"
          rel="noopener noreferrer"
        >
          {t('admin.prospects.exportCsv')}
        </a>
      </div>

      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
      {busy && !prospects && !feedback && <p className="muted">{t('common.loading')}</p>}

      {sub === 'prospects' && (
        <table>
            <thead>
              <tr>
                <th>{t('admin.prospects.hospital')}</th>
                <th>{t('admin.prospects.email')}</th>
                <th>{t('admin.prospects.status')}</th>
                <th>{t('admin.prospects.demo')}</th>
                <th>{t('admin.prospects.created')}</th>
                <th>{t('admin.prospects.notes')}</th>
              </tr>
            </thead>
            <tbody>
              {(prospects ?? []).map((p) => (
                <tr key={p.id}>
                  <td>
                    <strong>{p.hospital_name}</strong>
                    <div className="muted">
                      {p.slug} · {p.locale}
                    </div>
                  </td>
                  <td>
                    <a href={`mailto:${p.email}`}>{p.email}</a>
                    {!p.email_sent && p.email_error && (
                      <div className="error-text" title={p.email_error}>
                        {t('admin.prospects.emailError')}
                      </div>
                    )}
                    {!p.email_sent &&
                      p.email_error &&
                      p.demo_expires_at &&
                      new Date(p.demo_expires_at).getTime() > Date.now() && (
                      <button
                        className="ghost"
                        title={t('admin.prospects.resendHint')}
                        onClick={() => void resendProspectEmail(p)}
                      >
                        {t('admin.prospects.resendEmail')}
                      </button>
                    )}
                  </td>
                  <td>
                    <select
                      value={p.status}
                      onChange={(e) => void changeProspectStatus(p, e.target.value)}
                    >
                      {PROSPECT_STATUSES.map((s) => (
                        <option key={s} value={s}>
                          {t(`admin.prospects.statuses.${s}`)}
                        </option>
                      ))}
                    </select>
                  </td>
                  <td>{fmtDate(p.demo_expires_at)}</td>
                  <td>{fmtDate(p.created_at)}</td>
                  <td>
                    <NotesEditor
                      value={p.notes ?? ''}
                      onSave={(v) => void saveProspectNotes(p, v)}
                      label={t('admin.prospects.notes')}
                    />
                  </td>
                </tr>
              ))}
              {prospects && prospects.length === 0 && (
                <tr>
                  <td colSpan={6} className="empty">
                    {t('admin.prospects.noProspects')}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
      )}

      {sub === 'feedback' && (
        <table>
            <thead>
              <tr>
                <th>{t('admin.prospects.category')}</th>
                <th>{t('admin.prospects.message')}</th>
                <th>{t('admin.prospects.hospital')}</th>
                <th>{t('admin.prospects.source')}</th>
                <th>{t('admin.prospects.status')}</th>
                <th>{t('admin.prospects.date')}</th>
              </tr>
            </thead>
            <tbody>
              {(feedback ?? []).map((f) => (
                <tr key={f.id}>
                  <td>{t(`admin.prospects.cats.${f.category}`)}</td>
                  <td style={{ maxWidth: '26rem' }}>
                    {f.message}
                    {f.email && <div className="muted">{f.email}</div>}
                  </td>
                  <td>
                    {f.hospital_name ?? '—'}
                    {f.tenant_slug && <div className="muted">{f.tenant_slug}</div>}
                  </td>
                  <td>{t(`admin.prospects.sources.${f.source}`)}</td>
                  <td>
                    <select
                      value={f.status}
                      onChange={(e) => void changeFeedbackStatus(f, e.target.value)}
                    >
                      {FEEDBACK_STATUSES.map((s) => (
                        <option key={s} value={s}>
                          {t(`admin.prospects.feedbackStatuses.${s}`)}
                        </option>
                      ))}
                    </select>
                  </td>
                  <td>{fmtDate(f.created_at)}</td>
                </tr>
              ))}
              {feedback && feedback.length === 0 && (
                <tr>
                  <td colSpan={6} className="empty">
                    {t('admin.prospects.noFeedback')}
                  </td>
                </tr>
              )}
            </tbody>
          </table>
      )}
    </section>
  );
}

/** A small click-to-edit notes cell. */
function NotesEditor({
  value,
  onSave,
  label,
}: {
  value: string;
  onSave: (v: string) => void;
  label: string;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(value);

  if (!editing) {
    return (
      <button
        type="button"
        className="ghost"
        style={{ textAlign: 'left', whiteSpace: 'pre-wrap' }}
        title={label}
        onClick={() => {
          setDraft(value);
          setEditing(true);
        }}
      >
        {value || '—'}
      </button>
    );
  }
  return (
    <div>
      <textarea
        rows={3}
        value={draft}
        onChange={(e) => setDraft(e.target.value)}
        aria-label={label}
      />
      <div style={{ display: 'flex', gap: '0.4rem', marginTop: '0.3rem' }}>
        <button
          type="button"
          className="primary"
          onClick={() => {
            setEditing(false);
            if (draft !== value) onSave(draft);
          }}
        >
          OK
        </button>
        <button type="button" className="ghost" onClick={() => setEditing(false)}>
          ✕
        </button>
      </div>
    </div>
  );
}
