/**
 * Administration.
 *
 * Everything here changes how the policy engine behaves for every user, so the
 * tabs are separated by how dangerous they are rather than by entity: age bands
 * and the compatibility matrix are the load-bearing configuration, users and
 * blocks are day-to-day, and the audit log is what you read afterwards.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import type { Bootstrap, CompatRule, ProfileTag } from '../types';
import { useBedIndex } from '../hooks/useBedIndex';
import { BrandingTab } from './admin/Branding';
import { PolicyTab } from './admin/Policy';
import { StructureTab } from './admin/Structure';
import { inputToIso, zonedInputValue } from '../hospitalTime';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

type Tab = 'branding' | 'policy' | 'structure' | 'bands' | 'compatibility' | 'users' | 'blocks' | 'audit';

const TABS: Tab[] = [
  'branding',
  'policy',
  'structure',
  'bands',
  'compatibility',
  'users',
  'blocks',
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
      {tab === 'blocks' && <BlocksTab boot={boot} />}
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
          </tr>
        </thead>
        <tbody>
          {users.map((u, i) => {
            const row = u as Record<string, unknown>;
            return (
              <tr key={String(row.username ?? i)}>
                <td>{String(row.username ?? '')}</td>
                <td>{String(row.display_name ?? '')}</td>
                <td>
                  {t(`role.${String(row.role ?? 'viewer')}`, {
                    defaultValue: String(row.role ?? ''),
                  })}
                </td>
                <td>{String(row.locale ?? '')}</td>
                <td>{row.is_active ? t('common.yes') : t('common.no')}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function BlocksTab({ boot }: { boot: Bootstrap }) {
  const { t } = useTranslation();
  const { all: allBeds } = useBedIndex();
  const [kind, setKind] = useState('maintenance');
  const [bedId, setBedId] = useState('');
  // A block that starts at the hospital's "now", not the browser's or UTC's.
  const tz = boot.hospital?.timezone;
  const [starts, setStarts] = useState(() => zonedInputValue(tz));
  const [ends, setEnds] = useState('');
  const [reason, setReason] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [placed, setPlaced] = useState<string | null>(null);

  const beds = allBeds().map(([id, info]) => ({
    id,
    label: `${info.label} — ${info.unitName}`,
  }));

  async function place() {
    setError(null);
    try {
      const res = await api.admin.createBlock({
        bed_id: bedId,
        kind,
        starts_at: inputToIso(starts, tz),
        ends_at: ends ? new Date(ends).toISOString() : null,
        reason: reason || null,
      });
      setPlaced(res.id);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <div className="card">
      {error && <p className="error-text">{error}</p>}
      {placed && <p className="ok-text">{placed}</p>}

      <div className="grid-controls">
        <div>
          <label>{t('admin.blocks.kind')}</label>
          <select value={kind} onChange={(e) => setKind(e.target.value)}>
            {['maintenance', 'cleaning', 'out_of_service', 'buffer'].map((k) => (
              <option key={k} value={k}>
                {t(`admin.blocks.kinds.${k}`)}
              </option>
            ))}
          </select>
        </div>
        <div>
          <label>{t('admin.blocks.bed')}</label>
          <select value={bedId} onChange={(e) => setBedId(e.target.value)}>
            <option value="">—</option>
            {beds.map((b) => (
              <option key={b.id} value={b.id}>
                {b.label}
              </option>
            ))}
          </select>
        </div>
        <div>
          <label>{t('admin.blocks.starts')}</label>
          <input type="datetime-local" value={starts} onChange={(e) => setStarts(e.target.value)} />
        </div>
        <div>
          <label>{t('admin.blocks.ends')}</label>
          <input type="datetime-local" value={ends} onChange={(e) => setEnds(e.target.value)} />
        </div>
      </div>
      <div style={{ marginTop: '0.6rem' }}>
        <label>
          {t('common.reason')} <span className="muted">({t('common.optional')})</span>
        </label>
        <input value={reason} onChange={(e) => setReason(e.target.value)} />
      </div>
      <div className="row" style={{ marginTop: '0.8rem' }}>
        <button className="primary" disabled={!bedId} onClick={() => void place()}>
          {t('admin.blocks.add')}
        </button>
      </div>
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
