/**
 * Administration.
 *
 * Everything here changes how the policy engine behaves for every user, so the
 * tabs are separated by how dangerous they are rather than by entity: age bands
 * and the compatibility matrix are the load-bearing configuration, the two
 * vocabularies and the users are day-to-day, and the audit log is what you read
 * afterwards.
 *
 * Placing a block is not here. A blocked bed is an operational act by the ward
 * that notices the problem, so it lives in the Lits module; what is administered
 * here is the list of reasons a block can be filed under.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import type { Bootstrap, CompatRule, ProfileTag } from '../types';
import { BrandingTab } from './admin/Branding';
import { PolicyTab } from './admin/Policy';
import { StructureTab } from './admin/Structure';
import { BlockReasonsTab } from './admin/BlockReasons';
import { RoomTypesTab } from './admin/RoomTypes';
import { UnitProfilesTab } from './admin/UnitProfiles';
import { DataTab } from './admin/Data';
import { ProspectsTab } from './admin/Prospects';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

type Tab =
  | 'branding'
  | 'policy'
  | 'structure'
  | 'bands'
  | 'compatibility'
  | 'users'
  | 'blockReasons'
  | 'roomTypes'
  | 'unitProfiles'
  | 'prospects'
  | 'data'
  | 'audit';

const TABS: Tab[] = [
  'branding',
  'policy',
  'structure',
  'bands',
  'compatibility',
  'users',
  'blockReasons',
  'roomTypes',
  'unitProfiles',
  'prospects',
  'data',
  'audit',
];

export function AdminPage({ boot, user }: Props) {
  const { t } = useTranslation();
  const [tab, setTab] = useState<Tab>('branding');

  if (user.role !== 'admin') {
    return <div className="empty">{t('check.blockedTitle')}</div>;
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('admin.title')}</h1>
      </div>

      <div className="tabs">
        {TABS.map((x) => (
          <button
            key={x}
            className={tab === x ? 'active' : undefined}
            onClick={() => setTab(x)}
          >
            {t(`admin.tabs.${x}`)}
          </button>
        ))}
      </div>

      {tab === 'branding' && <BrandingTab boot={boot} />}
      {tab === 'policy' && <PolicyTab boot={boot} />}
      {tab === 'structure' && <StructureTab boot={boot} />}
      {tab === 'bands' && <BandsTab boot={boot} />}
      {tab === 'compatibility' && <CompatibilityTab boot={boot} />}
      {tab === 'users' && <UsersTab />}
      {tab === 'blockReasons' && <BlockReasonsTab />}
      {tab === 'roomTypes' && <RoomTypesTab />}
      {tab === 'unitProfiles' && <UnitProfilesTab />}
      {tab === 'prospects' && <ProspectsTab />}
      {tab === 'data' && <DataTab />}
      {tab === 'audit' && <AuditTab />}
    </>
  );
}

function BandsTab({ boot }: { boot: Bootstrap }) {
  const { t, i18n } = useTranslation();
  const [bands, setBands] = useState(boot.bands);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [draft, setDraft] = useState({ code: '', min_age: 0, max_age: 120, color: '#38bdf8', icon: '•' });

  const reload = useCallback(async () => {
    try {
      setBands((await api.admin.bands()) as typeof bands);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  async function add() {
    setError(null);
    try {
      await api.admin.createBand({
        ...draft,
        max_age: draft.max_age >= 120 ? null : draft.max_age,
      });
      await reload();
      setDraft({ ...draft, code: '' });
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function remove(id: string) {
    if (!window.confirm(`${t('common.confirm')} ?`)) return;
    try {
      await api.admin.deleteBand(id);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  async function validate() {
    setError(null);
    setNote(null);
    try {
      const res = (await api.admin.validateBands({ bands })) as { valid: boolean };
      setNote(res.valid ? t('admin.bands.valid') : t('admin.bands.maxReached'));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <div className="card">
      <p className="muted">{t('admin.bands.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {note && <p className="ok-text">{note}</p>}

      <table>
        <thead>
          <tr>
            <th>{t('admin.bands.code')}</th>
            <th>{t('admin.bands.label')}</th>
            <th>{t('admin.bands.minAge')}</th>
            <th>{t('admin.bands.maxAge')}</th>
            <th>{t('admin.bands.color')}</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {bands.map((b) => (
            <tr key={b.id}>
              <td>
                <span
                  className="band-dot"
                  style={{ background: b.color, marginRight: '0.4rem' }}
                />
                {b.code}
              </td>
              <td>{b.labels?.[i18n.language] ?? b.labels?.fr ?? b.code}</td>
              <td>{b.min_age}</td>
              <td>{b.max_age ?? t('admin.bands.openEnded')}</td>
              <td>{b.color}</td>
              <td>
                <button className="danger" onClick={() => void remove(b.id)}>
                  ✕
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>

      <h3 style={{ marginTop: '1rem' }}>{t('admin.bands.addBand')}</h3>
      <div className="grid-controls">
        <div>
          <label>{t('admin.bands.code')}</label>
          <input value={draft.code} onChange={(e) => setDraft({ ...draft, code: e.target.value })} />
        </div>
        <div>
          <label>{t('admin.bands.minAge')}</label>
          <input
            type="number"
            value={draft.min_age}
            onChange={(e) => setDraft({ ...draft, min_age: Number(e.target.value) })}
          />
        </div>
        <div>
          <label>{t('admin.bands.maxAge')}</label>
          <input
            type="number"
            value={draft.max_age}
            onChange={(e) => setDraft({ ...draft, max_age: Number(e.target.value) })}
          />
        </div>
        <div>
          <label>{t('admin.bands.color')}</label>
          <input
            type="color"
            value={draft.color}
            onChange={(e) => setDraft({ ...draft, color: e.target.value })}
          />
        </div>
      </div>
      <div className="row" style={{ marginTop: '0.8rem' }}>
        <button className="primary" disabled={!draft.code} onClick={() => void add()}>
          {t('admin.bands.addBand')}
        </button>
        <button onClick={() => void validate()}>{t('admin.bands.validate')}</button>
      </div>
    </div>
  );
}

const VERDICTS = ['ok', 'warn', 'block'] as const;

function CompatibilityTab({ boot }: { boot: Bootstrap }) {
  const { t } = useTranslation();
  const [rules, setRules] = useState<CompatRule[]>(boot.compatibility);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);

  const tags: ProfileTag[] = boot.profile_tags;

  function verdictFor(existing: string, incoming: string) {
    return rules.find((r) => r.existing === existing && r.incoming === incoming)?.verdict ?? null;
  }

  async function cycle(existing: string, incoming: string) {
    if (existing === incoming) return;
    const cur = verdictFor(existing, incoming);
    const next = VERDICTS[(VERDICTS.indexOf((cur ?? 'ok') as (typeof VERDICTS)[number]) + 1) % 3];
    try {
      await api.admin.setCompatibility({
        existing_tag: existing,
        incoming_tag: incoming,
        verdict: next,
        symmetric: true,
      });
      // Both directions move together, which is almost always what a ward means.
      setRules((prev) => {
        const without = prev.filter(
          (r) =>
            !(r.existing === existing && r.incoming === incoming) &&
            !(r.existing === incoming && r.incoming === existing),
        );
        return [
          ...without,
          { existing, incoming, verdict: next },
          { existing: incoming, incoming: existing, verdict: next },
        ];
      });
      setSaved(true);
      setError(null);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <div className="card">
      <p className="muted">{t('admin.compatibility.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {saved && <p className="ok-text">{t('admin.compatibility.saved')}</p>}

      <div style={{ overflow: 'auto' }}>
        <table className="matrix">
          <thead>
            <tr>
              <th>{t('admin.compatibility.existing')} ↓ / {t('admin.compatibility.incoming')} →</th>
              {tags.map((c) => (
                <th key={c.code}>{c.code}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {tags.map((r) => (
              <tr key={r.code}>
                <th>{r.code}</th>
                {tags.map((c) => {
                  const v = verdictFor(r.code, c.code);
                  return (
                    <td key={c.code}>
                      {r.code === c.code ? (
                        '—'
                      ) : (
                        <button
                          className={v ?? 'ok'}
                          onClick={() => void cycle(r.code, c.code)}
                          title={v ? t(`admin.compatibility.${v}`) : t('admin.compatibility.ok')}
                        >
                          {v ? t(`admin.compatibility.${v}`) : 'ok'}
                        </button>
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function UsersTab() {
  const { t } = useTranslation();
  const [users, setUsers] = useState<unknown[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setUsers((await api.admin.users()) as unknown[]);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  async function toggleExport(id: string, allowed: boolean) {
    setBusy(id);
    setError(null);
    try {
      const updated = (await api.admin.setExportAllowed(id, allowed)) as Record<string, unknown>;
      setUsers((prev) =>
        prev.map((u) => {
          const row = u as Record<string, unknown>;
          return String(row.id ?? '') === id ? { ...row, ...updated } : row;
        }),
      );
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <div className="card">
      {error && <p className="error-text">{error}</p>}
      <table>
        <thead>
          <tr>
            <th>{t('admin.users.username')}</th>
            <th>{t('admin.users.displayName')}</th>
            <th>{t('admin.users.role')}</th>
            <th>{t('admin.users.locale')}</th>
            <th>{t('admin.users.active')}</th>
            <th>{t('admin.users.export')}</th>
          </tr>
        </thead>
        <tbody>
          {users.map((u, i) => {
            const row = u as Record<string, unknown>;
            const id = String(row.id ?? '');
            const isAdmin = String(row.role ?? '') === 'admin';
            const allowed = Boolean(row.export_allowed);
            return (
              <tr key={id || String(row.username ?? i)}>
                <td>{String(row.username ?? '')}</td>
                <td>{String(row.display_name ?? '')}</td>
                <td>
                  {t(`role.${String(row.role ?? 'viewer')}`, {
                    defaultValue: String(row.role ?? ''),
                  })}
                </td>
                <td>{String(row.locale ?? '')}</td>
                <td>{row.is_active ? t('common.yes') : t('common.no')}</td>
                <td>
                  {/* The grant is a checkbox rather than a badge because it is
                      meant to be changed here. Admins are shown as allowed but
                      locked: the flag cannot restrict them, and a checkbox that
                      appeared to uncheck itself would be a lie about what was
                      revoked. */}
                  <input
                    type="checkbox"
                    checked={isAdmin || allowed}
                    disabled={isAdmin || busy === id}
                    title={
                      isAdmin
                        ? t('admin.users.exportAdminImplicit')
                        : t('admin.users.exportHint')
                    }
                    aria-label={t('admin.users.export')}
                    onChange={(e) => void toggleExport(id, e.target.checked)}
                  />
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function AuditTab() {
  const { t } = useTranslation();
  const [rows, setRows] = useState<unknown[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setRows((await api.admin.audit(200)) as unknown[]);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div className="card">
      {error && <p className="error-text">{error}</p>}
      {rows.length === 0 ? (
        <div className="empty">{t('admin.audit.empty')}</div>
      ) : (
        <table>
          <thead>
            <tr>
              <th>{t('admin.audit.when')}</th>
              <th>{t('admin.audit.actor')}</th>
              <th>{t('admin.audit.action')}</th>
              <th>{t('admin.audit.entity')}</th>
              <th>{t('common.reason')}</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((r, i) => {
              const row = r as Record<string, unknown>;
              return (
                <tr key={i}>
                  <td className="muted">
                    {row.created_at ? new Date(String(row.created_at)).toLocaleString() : ''}
                  </td>
                  <td>{String(row.actor ?? '')}</td>
                  <td>{String(row.action ?? '')}</td>
                  <td>{String(row.entity_type ?? '')}</td>
                  <td className="muted">
                    {row.detail ? JSON.stringify(row.detail) : ''}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      )}
    </div>
  );
}
