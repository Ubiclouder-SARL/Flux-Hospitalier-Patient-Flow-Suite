/**
 * Operating policy, global and per-unit.
 *
 * The screen is a diff, not a form. Every row shows what is set at this
 * layer, what actually applies, and what it would be if unset — because
 * "I set 90" and "I inherited 90" look identical on a single-value screen
 * and mean completely different things when someone asks why the ward
 * behaves the way it does.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import type { Bootstrap, EffectivePolicy, Policy, PolicyView, UnitPolicyView } from '../../types';

const VERDICTS = ['ok', 'warn', 'block'] as const;

const POLICY_FIELDS: { key: keyof Policy; kind: 'int' | 'bool' | 'verdict' }[] = [
  { key: 'cleaning_minutes', kind: 'int' },
  { key: 'visits_grace_minutes', kind: 'int' },
  { key: 'rentals_overdue_grace_days', kind: 'int' },
  { key: 'unmapped_verdict', kind: 'verdict' },
  { key: 'overflow_allowed', kind: 'bool' },
];

/** Reads a resolved policy value by knob name. The knob keys are the same in
 *  `Policy` and `EffectivePolicy`; this keeps the cast in one place. */
const at = (p: EffectivePolicy, key: string): unknown =>
  (p as unknown as Record<string, unknown>)[key];

export function PolicyTab({ boot }: { boot: Bootstrap }) {
  const { t } = useTranslation();
  const [view, setView] = useState<PolicyView | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [openUnit, setOpenUnit] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setView(await api.admin.policy());
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  if (!view) {
    return (
      <div className="card">
        {error && <p className="error-text">{error}</p>}
        <p className="muted">{t('common.loading')}</p>
      </div>
    );
  }

  return (
    <>
      <div className="card">
        <h2>{t('admin.policy.global')}</h2>
        <p className="muted">{t('admin.policy.globalIntro')}</p>
        {error && <p className="error-text">{error}</p>}
        {note && <p className="ok-text">{note}</p>}
        <PolicyEditor
          fields={POLICY_FIELDS}
          values={view.global}
          effective={view.global_effective}
          beneath={view.defaults}
          onSave={async (next) => {
            await api.admin.setGlobalPolicy(next);
            await load();
            setNote(t('admin.policy.saved'));
          }}
        />
      </div>

      <div className="card">
        <h2>{t('admin.policy.units')}</h2>
        <p className="muted">{t('admin.policy.unitsIntro')}</p>
        <table>
          <thead>
            <tr>
              <th>{t('admin.blocks.unit')}</th>
              <th>{t('admin.policy.knobDiffs')}</th>
              <th>{t('admin.policy.ruleOverrides')}</th>
              <th>{t('common.actions')}</th>
            </tr>
          </thead>
          <tbody>
            {view.units.map((u) => {
              const changed = POLICY_FIELDS.filter((f) => u.overrides[f.key] != null);
              return (
                <tr key={u.unit_id}>
                  <td>{u.unit_name}</td>
                  <td>
                    {changed.length === 0 ? (
                      <span className="muted">{t('admin.policy.inheritsAll')}</span>
                    ) : (
                      changed.map((f) => (
                        <span key={f.key} className="chip">
                          {t(`admin.policy.knob.${f.key}`)}:{' '}
                          <strong>{String(u.overrides[f.key])}</strong>
                        </span>
                      ))
                    )}
                  </td>
                  <td>
                    {u.compat.length === 0 ? (
                      <span className="muted">—</span>
                    ) : (
                      <span className="chip">
                        {t('admin.policy.overrideCount', { count: u.compat.length })}
                      </span>
                    )}
                    {u.clamped.length > 0 && (
                      <span className="chip danger">
                        {t('admin.policy.clampedCount', { count: u.clamped.length })}
                      </span>
                    )}
                  </td>
                  <td>
                    <button onClick={() => setOpenUnit(openUnit === u.unit_id ? null : u.unit_id)}>
                      {openUnit === u.unit_id ? t('common.close') : t('common.edit')}
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>

      {openUnit && (
        <UnitPolicyPanel
          boot={boot}
          unit={view.units.find((u) => u.unit_id === openUnit)!}
          globalEffective={view.global_effective}
          onDone={(msg) => {
            void load();
            setNote(msg);
          }}
        />
      )}
    </>
  );
}

/**
 * One unit's rulebook.
 *
 * The clamped list renders above everything else. An override sitting in the
 * database doing nothing because a hard floor outranks it is the worst
 * possible state: the person who set it believes the ward runs on their
 * rule. Showing it first is the difference between a safety setting and a
 * safety fiction.
 */
function UnitPolicyPanel({
  boot,
  unit,
  globalEffective,
  onDone,
}: {
  boot: Bootstrap;
  unit: UnitPolicyView;
  globalEffective: EffectivePolicy;
  onDone: (msg: string) => void;
}) {
  const { t } = useTranslation();
  const [error, setError] = useState<string | null>(null);
  const [reason, setReason] = useState('');
  const [pair, setPair] = useState({ existing_tag: '', incoming_tag: '', verdict: 'warn' });
  const [symmetric, setSymmetric] = useState(true);

  async function addOverride() {
    setError(null);
    if (!pair.existing_tag || !pair.incoming_tag) {
      setError(t('admin.policy.pickBothTags'));
      return;
    }
    if (!reason.trim()) {
      setError(t('admin.policy.reasonRequired'));
      return;
    }
    try {
      await api.admin.setUnitCompat(unit.unit_id, { ...pair, reason: reason.trim(), symmetric });
      setReason('');
      onDone(t('admin.policy.overrideAdded'));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }

  return (
    <div className="card">
      <h2>{t('admin.policy.unitTitle', { unit: unit.unit_name })}</h2>
      {error && <p className="error-text">{error}</p>}

      {unit.clamped.length > 0 && (
        <div className="alert danger">
          <strong>{t('admin.policy.clampedTitle')}</strong>
          <ul>
            {unit.clamped.map((c, i) => (
              <li key={i}>
                {c.existing_tag} + {c.incoming_tag}: {t('admin.policy.asked')} <code>{c.asked}</code>{' '}
                {t('admin.policy.floorIs')} <code>{c.floor}</code>
              </li>
            ))}
          </ul>
          <p className="muted">{t('admin.policy.clampedWhy')}</p>
        </div>
      )}

      <h3>{t('admin.policy.scalarKnobs')}</h3>
      <PolicyEditor
        fields={POLICY_FIELDS}
        values={unit.overrides}
        effective={unit.effective}
        beneath={globalEffective}
        allowClearAll
        onSave={async (next) => {
          await api.admin.setUnitPolicy(unit.unit_id, next);
          onDone(t('admin.policy.saved'));
        }}
      />

      <h3>{t('admin.policy.compatOverrides')}</h3>
      {unit.compat.length === 0 ? (
        <p className="muted">{t('admin.policy.noCompatOverrides')}</p>
      ) : (
        <table>
          <thead>
            <tr>
              <th>{t('admin.compatibility.existing')}</th>
              <th>{t('admin.compatibility.incoming')}</th>
              <th>{t('admin.compatibility.verdict')}</th>
              <th>{t('admin.policy.reason')}</th>
              <th>{t('admin.policy.by')}</th>
              <th>{t('common.actions')}</th>
            </tr>
          </thead>
          <tbody>
            {unit.compat.map((c) => (
              <tr key={`${c.existing_tag}|${c.incoming_tag}`}>
                <td>{c.existing_tag}</td>
                <td>{c.incoming_tag}</td>
                <td>
                  <span className={`verdict-badge verdict-${c.verdict}`}>{c.verdict}</span>
                </td>
                <td>{c.reason}</td>
                <td>{c.updated_by ?? '—'}</td>
                <td>
                  <button
                    onClick={async () => {
                      setError(null);
                      try {
                        await api.admin.clearUnitCompat(unit.unit_id, c.existing_tag, c.incoming_tag);
                        onDone(t('admin.policy.overrideCleared'));
                      } catch (e) {
                        setError(e instanceof ApiError ? e.message : String(e));
                      }
                    }}
                  >
                    {t('common.delete')}
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <div className="form-grid">
        <div className="filter-group">
          <label htmlFor="ov-existing">{t('admin.compatibility.existing')}</label>
          <select
            id="ov-existing"
            value={pair.existing_tag}
            onChange={(e) => setPair({ ...pair, existing_tag: e.target.value })}
          >
            <option value="">{t('common.select')}</option>
            {boot.profile_tags.map((tg) => (
              <option key={tg.code} value={tg.code}>
                {tg.code}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="ov-incoming">{t('admin.compatibility.incoming')}</label>
          <select
            id="ov-incoming"
            value={pair.incoming_tag}
            onChange={(e) => setPair({ ...pair, incoming_tag: e.target.value })}
          >
            <option value="">{t('common.select')}</option>
            {boot.profile_tags.map((tg) => (
              <option key={tg.code} value={tg.code}>
                {tg.code}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="ov-verdict">{t('admin.compatibility.verdict')}</label>
          <select
            id="ov-verdict"
            value={pair.verdict}
            onChange={(e) => setPair({ ...pair, verdict: e.target.value })}
          >
            {VERDICTS.map((v) => (
              <option key={v} value={v}>
                {v}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="ov-sym">{t('admin.compatibility.symmetric')}</label>
          <input
            id="ov-sym"
            type="checkbox"
            checked={symmetric}
            onChange={(e) => setSymmetric(e.target.checked)}
          />
        </div>
      </div>
      <div className="filter-group">
        <label htmlFor="ov-reason">{t('admin.policy.reason')}</label>
        <input
          id="ov-reason"
          type="text"
          value={reason}
          placeholder={t('admin.policy.reasonPlaceholder')}
          onChange={(e) => setReason(e.target.value)}
        />
      </div>
      <div className="controls">
        <button className="primary" onClick={() => void addOverride()}>
          {t('admin.policy.addOverride')}
        </button>
      </div>
      <p className="muted">{t('admin.policy.symmetricHint')}</p>
    </div>
  );
}

/**
 * A layer of scalar knobs.
 *
 * `beneath` is what applies if this layer says nothing. At the global layer
 * that is the built-in default; at a unit layer it is the resolved global.
 * Without that column the two layers are indistinguishable on screen.
 */
function PolicyEditor({
  fields,
  values,
  effective,
  beneath,
  allowClearAll,
  onSave,
}: {
  fields: { key: keyof Policy; kind: 'int' | 'bool' | 'verdict' }[];
  values: Policy;
  effective: EffectivePolicy;
  beneath: EffectivePolicy;
  allowClearAll?: boolean;
  onSave: (next: Policy) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<Policy>(values);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => setDraft(values), [values]);

  async function save() {
    setBusy(true);
    setError(null);
    try {
      await onSave(draft);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      {error && <p className="error-text">{error}</p>}
      <table>
        <thead>
          <tr>
            <th>{t('admin.policy.knobLabel')}</th>
            <th>{t('admin.policy.setHere')}</th>
            <th>{t('admin.policy.applies')}</th>
            <th>{t('admin.policy.ifUnset')}</th>
          </tr>
        </thead>
        <tbody>
          {fields.map((f) => {
            const here = draft[f.key];
            return (
              <tr key={f.key}>
                <td>{t(`admin.policy.knob.${f.key}`)}</td>
                <td>
                  {f.kind === 'bool' ? (
                    <select
                      aria-label={t(`admin.policy.knob.${f.key}`)}
                      value={here == null ? '' : String(here)}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          [f.key]: e.target.value === '' ? null : e.target.value === 'true',
                        })
                      }
                    >
                      <option value="">{t('admin.policy.inherit')}</option>
                      <option value="true">{t('common.yes')}</option>
                      <option value="false">{t('common.no')}</option>
                    </select>
                  ) : f.kind === 'verdict' ? (
                    <select
                      aria-label={t(`admin.policy.knob.${f.key}`)}
                      value={(here as string | null | undefined) ?? ''}
                      onChange={(e) =>
                        setDraft({ ...draft, [f.key]: e.target.value === '' ? null : e.target.value })
                      }
                    >
                      <option value="">{t('admin.policy.inherit')}</option>
                      {VERDICTS.map((v) => (
                        <option key={v} value={v}>
                          {v}
                        </option>
                      ))}
                    </select>
                  ) : (
                    <input
                      type="number"
                      min={0}
                      aria-label={t(`admin.policy.knob.${f.key}`)}
                      value={here == null ? '' : String(here)}
                      placeholder={t('admin.policy.inherit')}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          [f.key]: e.target.value === '' ? null : Number(e.target.value),
                        })
                      }
                    />
                  )}
                </td>
                <td>
                  <code>{String(at(effective, f.key))}</code>
                </td>
                <td className="muted">
                  <code>{String(at(beneath, f.key))}</code>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <div className="controls">
        <button className="primary" disabled={busy} onClick={() => void save()}>
          {t('common.save')}
        </button>
        {allowClearAll && (
          <button disabled={busy} onClick={() => setDraft({})}>
            {t('admin.policy.clearAll')}
          </button>
        )}
      </div>
    </>
  );
}
