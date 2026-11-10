/**
 * The unit profile registry.
 *
 * Same shape as the room types — codes with three labels, retired rather than
 * deleted — with two things the other registries do not have:
 *
 *   - room-attribute defaults the ward passes down to its rooms, resolved by
 *     the loader against each room's own overrides;
 *   - a matching policy: scoring weights, which warnings a ward tightens into
 *     blocks, and which warnings it ignores.
 *
 * Neither is a second rulebook. The hard checks — occupied, blocked, full,
 * sex, inactive — stay in code and are not configurable; a profile can only
 * raise a severity, never lower one.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { UnitProfile } from '../../types';

const LOCALES = ['fr', 'en', 'de'] as const;

/** The attributes a profile can default. `single` is derived from capacity. */
const PROFILE_ATTRS = [
  'private_bath',
  'window',
  'quiet',
  'near_nurses_base',
  'accessible',
  'bariatric',
  'isolation',
  'monitored',
] as const;

/** The scoring coefficients, in the order the engine reads them. */
const WEIGHT_KEYS = [
  'same_unit',
  'same_pole',
  'primary_specialty',
  'overflow',
  'grade_surplus',
  'grade_surplus_cap',
  'band_allowed',
  'no_mixed_bands',
  'move_penalty',
] as const;

/** The checks a ward may tighten from a warning into a block. */
const ESCALATE_KEYS = [
  'mixed_age_bands',
  'band_not_allowed',
  'specialty_not_allowed',
] as const;

interface Draft {
  code: string;
  labels: Record<string, string>;
  attrs: Set<string>;
  weights: Record<string, string>;
  escalate: Record<string, string>;
  ignore: string[];
  sort: string;
  active: boolean;
}

const EMPTY: Draft = {
  code: '',
  labels: { fr: '', en: '', de: '' },
  attrs: new Set(),
  weights: {},
  escalate: {},
  ignore: [],
  sort: '',
  active: true,
};

function draftFrom(profile: UnitProfile | null): Draft {
  if (!profile) return { ...EMPTY, labels: { fr: '', en: '', de: '' }, attrs: new Set() };
  const policy = profile.policy ?? {};
  const weights: Record<string, string> = {};
  for (const k of WEIGHT_KEYS) {
    const v = policy.weights?.[k];
    weights[k] = v === undefined ? '' : String(v);
  }
  const escalate: Record<string, string> = {};
  for (const k of ESCALATE_KEYS) escalate[k] = policy.escalate?.[k] ?? '';
  return {
    code: profile.code,
    labels: { fr: profile.code, en: '', de: '', ...(profile.labels ?? {}) },
    attrs: new Set(
      Object.entries(profile.attrs ?? {})
        .filter(([, on]) => on)
        .map(([name]) => name),
    ),
    weights,
    escalate,
    ignore: policy.ignore ?? [],
    sort: String(profile.sort_order),
    active: profile.is_active,
  };
}

export function UnitProfilesTab() {
  const { t } = useTranslation();
  const [profiles, setProfiles] = useState<UnitProfile[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft>(EMPTY);

  const reload = useCallback(async () => {
    try {
      setProfiles(await api.admin.unitProfiles());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  function toggleAttr(name: string) {
    setDraft((prev) => {
      const next = new Set(prev.attrs);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return { ...prev, attrs: next };
    });
  }

  async function save() {
    if (busy) return;
    if (!draft.labels.fr.trim()) {
      setError(t('admin.blockReasons.needLabel'));
      return;
    }
    if (!editing && !draft.code.trim()) {
      setError(t('admin.unitProfiles.needCode'));
      return;
    }
    setBusy(true);
    setError(null);
    const weights: Record<string, number> = {};
    for (const k of WEIGHT_KEYS) {
      const raw = (draft.weights[k] ?? '').trim();
      if (raw !== '') weights[k] = Number(raw);
    }
    const escalate: Record<string, string> = {};
    for (const k of ESCALATE_KEYS) if (draft.escalate[k]) escalate[k] = draft.escalate[k];
    const body: Record<string, unknown> = {
      code: draft.code.trim().toLowerCase(),
      labels: draft.labels,
      attrs: Object.fromEntries([...draft.attrs].map((a) => [a, true])),
      policy: { weights, escalate, ignore: draft.ignore },
      sort_order: draft.sort === '' ? 0 : Number(draft.sort),
      is_active: draft.active,
    };
    try {
      if (editing) {
        delete body.code;
        await api.admin.updateUnitProfile(editing, body);
        setNote(t('admin.unitProfiles.saved'));
      } else {
        await api.admin.createUnitProfile(body);
        setNote(t('admin.unitProfiles.created'));
      }
      setEditing(null);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove(profile: UnitProfile) {
    if (busy || !profile.deletable) return;
    if (!window.confirm(t('admin.structure.confirmDelete', { name: profile.code }))) return;
    setBusy(true);
    setError(null);
    try {
      await api.admin.deleteUnitProfile(profile.code);
      if (editing === profile.code) setEditing(null);
      setNote(t('admin.unitProfiles.deleted'));
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const stats = profiles
    ? [
        { value: profiles.length, label: t('admin.unitProfiles.title') },
        {
          value: profiles.filter((p) => p.is_active).length,
          label: t('admin.unitProfiles.active'),
        },
        {
          value: profiles.reduce((n, p) => n + p.units_using, 0),
          label: t('admin.structure.units'),
        },
      ]
    : [];

  return (
    <>
      <p className="muted">{t('admin.unitProfiles.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      {profiles && <SummaryStrip stats={stats} />}

      <div className="card">
        <div className="row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
          <h2>{t('admin.unitProfiles.title')}</h2>
          <button
            type="button"
            className="primary"
            disabled={busy || editing === ''}
            onClick={() => {
              setDraft(draftFrom(null));
              setEditing('');
              setNote(null);
            }}
          >
            {t('admin.unitProfiles.add')}
          </button>
        </div>

        {!profiles ? (
          <div className="empty">{t('common.loading')}</div>
        ) : profiles.length === 0 ? (
          <div className="empty">{t('common.noResults')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('admin.unitProfiles.label')}</th>
                <th>{t('admin.unitProfiles.code')}</th>
                <th>{t('admin.unitProfiles.attrs')}</th>
                <th>{t('admin.structure.units')}</th>
                <th>{t('admin.structure.active')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {profiles.map((p) =>
                editing === p.code ? (
                  <tr key={p.code}>
                    <td colSpan={6}>
                      <ProfileEditor
                        draft={draft}
                        setDraft={setDraft}
                        toggleAttr={toggleAttr}
                        busy={busy}
                        onSave={save}
                        onCancel={() => setEditing(null)}
                      />
                    </td>
                  </tr>
                ) : (
                  <tr key={p.code} className={p.is_active ? undefined : 'muted'}>
                    <td>
                      {p.labels?.fr || p.code}
                      {!p.is_active && (
                        <span className="muted"> ({t('admin.unitProfiles.retired')})</span>
                      )}
                      <div style={{ marginTop: '0.15rem' }}>
                        <button
                          type="button"
                          className="ghost small"
                          disabled={busy}
                          onClick={() => {
                            setDraft(draftFrom(p));
                            setEditing(p.code);
                            setNote(null);
                          }}
                        >
                          {t('common.edit')}
                        </button>
                      </div>
                    </td>
                    <td className="muted">{p.code}</td>
                    <td>
                      <span className="row wrap">
                        {PROFILE_ATTRS.filter((a) => p.attrs?.[a]).map((a) => (
                          <span className="chip" key={a}>
                            {t(`roomAttr.${a}`)}
                          </span>
                        ))}
                        {PROFILE_ATTRS.every((a) => !p.attrs?.[a]) && (
                          <span className="muted">—</span>
                        )}
                      </span>
                    </td>
                    <td>
                      {p.units_using > 0
                        ? t('admin.unitProfiles.unitsUsing', { count: p.units_using })
                        : t('admin.unitProfiles.unused')}
                    </td>
                    <td>{p.is_active ? t('common.yes') : t('common.no')}</td>
                    <td>
                      <button
                        type="button"
                        className="ghost small"
                        disabled={busy}
                        onClick={() => void remove(p)}
                        title={
                          p.deletable
                            ? t('common.delete')
                            : p.code === 'general'
                              ? t('admin.unitProfiles.defaultLocked')
                              : t('admin.unitProfiles.deleteBlocked', {
                                  count: p.units_using,
                                })
                        }
                      >
                        {t('common.delete')}
                      </button>
                    </td>
                  </tr>
                ),
              )}
            </tbody>
          </table>
        )}

        {editing === '' && (
          <div style={{ marginTop: '1rem' }}>
            <ProfileEditor
              draft={draft}
              setDraft={setDraft}
              toggleAttr={toggleAttr}
              busy={busy}
              onSave={save}
              onCancel={() => setEditing(null)}
            />
          </div>
        )}
      </div>
    </>
  );
}

function ProfileEditor({
  draft,
  setDraft,
  toggleAttr,
  busy,
  onSave,
  onCancel,
}: {
  draft: Draft;
  setDraft: (d: Draft) => void;
  toggleAttr: (name: string) => void;
  busy: boolean;
  onSave: () => Promise<void>;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const creating = draft.code === '' && !draft.labels.fr;

  return (
    <div className="grid-controls">
      <div>
        <label>{t('admin.unitProfiles.code')}</label>
        <input
          value={draft.code}
          disabled={!creating}
          placeholder="usld"
          onChange={(e) => setDraft({ ...draft, code: e.target.value.toLowerCase() })}
        />
        {!creating && <p className="muted">{t('admin.structure.codeLocked')}</p>}
      </div>
      {LOCALES.map((loc) => (
        <div key={loc}>
          <label>{loc.toUpperCase()}</label>
          <input
            value={draft.labels[loc] ?? ''}
            onChange={(e) =>
              setDraft({ ...draft, labels: { ...draft.labels, [loc]: e.target.value } })
            }
          />
        </div>
      ))}
      <div>
        <label>{t('admin.unitProfiles.sort')}</label>
        <input
          type="number"
          value={draft.sort}
          onChange={(e) => setDraft({ ...draft, sort: e.target.value })}
        />
      </div>
      <div>
        <label>{t('admin.structure.active')}</label>
        <input
          type="checkbox"
          checked={draft.active}
          onChange={(e) => setDraft({ ...draft, active: e.target.checked })}
        />
      </div>
      <div style={{ gridColumn: '1 / -1' }}>
        <label>{t('admin.unitProfiles.attrs')}</label>
        <p className="muted">{t('admin.unitProfiles.attrsHint')}</p>
        <div className="row wrap">
          {PROFILE_ATTRS.map((a) => (
            <label key={a} className="checkbox-line">
              <input
                type="checkbox"
                checked={draft.attrs.has(a)}
                onChange={() => toggleAttr(a)}
              />
              {t(`roomAttr.${a}`)}
            </label>
          ))}
        </div>
      </div>
      <div style={{ gridColumn: '1 / -1' }}>
        <label>{t('admin.unitProfiles.policy')}</label>
        <p className="muted">{t('admin.unitProfiles.policyHint')}</p>
        <div className="grid-controls">
          {WEIGHT_KEYS.map((k) => (
            <div key={k}>
              <label>{t(`admin.unitProfiles.weight.${k}`)}</label>
              <input
                type="number"
                value={draft.weights[k] ?? ''}
                placeholder="—"
                onChange={(e) =>
                  setDraft({ ...draft, weights: { ...draft.weights, [k]: e.target.value } })
                }
              />
            </div>
          ))}
        </div>
      </div>

      <div style={{ gridColumn: '1 / -1' }}>
        <label>{t('admin.unitProfiles.escalate')}</label>
        <p className="muted">{t('admin.unitProfiles.escalateHint')}</p>
        <div className="grid-controls">
          {ESCALATE_KEYS.map((k) => (
            <div key={k}>
              <label>{t(`admin.unitProfiles.escalateKey.${k}`)}</label>
              <select
                value={draft.escalate[k] ?? ''}
                onChange={(e) =>
                  setDraft({ ...draft, escalate: { ...draft.escalate, [k]: e.target.value } })
                }
              >
                <option value="">{t('admin.unitProfiles.inherit')}</option>
                <option value="warn">{t('admin.unitProfiles.sevWarn')}</option>
                <option value="block">{t('admin.unitProfiles.sevBlock')}</option>
              </select>
            </div>
          ))}
        </div>
        <label className="checkbox-line" style={{ marginTop: '0.4rem' }}>
          <input
            type="checkbox"
            checked={draft.ignore.includes('move_fatigue')}
            onChange={(e) =>
              setDraft({ ...draft, ignore: e.target.checked ? ['move_fatigue'] : [] })
            }
          />
          {t('admin.unitProfiles.ignoreMoveFatigue')}
        </label>
      </div>

      <div className="row" style={{ gridColumn: '1 / -1', marginTop: '0.6rem' }}>
        <button className="primary" disabled={busy} onClick={() => void onSave()}>
          {t('common.save')}
        </button>
        <button className="ghost" disabled={busy} onClick={onCancel}>
          {t('common.cancel')}
        </button>
      </div>
    </div>
  );
}
