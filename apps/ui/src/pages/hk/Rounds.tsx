/**
 * Housekeeping worklist.
 *
 * The crew's whole screen: jobs in the order they arrived, the checklist
 * inline rather than behind a modal, and one button per state transition.
 *
 * The sign-off control is disabled while a required item is unticked and names
 * the missing items next to itself. The server refuses the same way, but a
 * refusal that only appears after the click costs someone a wasted trip across
 * the ward — so the reason is shown before it, from the same `outstanding`
 * count the server computed.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, HkTurnover, HkTurnoverState } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, scopeUnitIds } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** States worth working from. `released` and `aborted` are history. */
const WORK_STATES = 'dirty,in_progress,cleaned,inspected';

/** Which transition button a job offers right now, if any. */
function actionFor(state: HkTurnoverState): 'start' | 'signoff' | 'inspect' | null {
  if (state === 'dirty') return 'start';
  if (state === 'in_progress') return 'signoff';
  if (state === 'cleaned') return 'inspect';
  return null;
}

export function HkRoundsPage({ boot }: Props) {
  const { t } = useTranslation();
  const [jobs, setJobs] = useState<HkTurnover[]>([]);
  const [stateFilter, setStateFilter] = useState('');
  const [unitFilter, setUnitFilter] = useState('');
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setJobs(
        await api.hygiene.turnovers({
          state: stateFilter || WORK_STATES,
          units: unitFilter ? scopeUnitIds(unitFilter, boot).join(',') : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [stateFilter, unitFilter, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  // Another crew member ticking a room is this screen's business immediately.
  useLive(liveMatcher(boot, 'hygiene', () => void load(), ['bed.']), () => void load());

  /**
   * The strip counts the jobs actually on screen, so it never disagrees with
   * the list under it. `outstanding` is the one that earns the warning: it is
   * the same number the server refuses sign-off on, so a crew that leaves it
   * non-zero has a job it cannot close.
   */
  const counts = useMemo(() => {
    const c = { dirty: 0, in_progress: 0, cleaned: 0, inspected: 0, outstanding: 0 };
    for (const j of jobs) {
      if (j.state === 'dirty') c.dirty += 1;
      else if (j.state === 'in_progress') c.in_progress += 1;
      else if (j.state === 'cleaned') c.cleaned += 1;
      else if (j.state === 'inspected') c.inspected += 1;
      c.outstanding += j.outstanding;
    }
    return c;
  }, [jobs]);

  async function run(id: string, fn: () => Promise<unknown>) {
    setBusy(id);
    try {
      await fn();
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function toggle(job: HkTurnover, code: string, checked: boolean) {
    setBusy(job.id);
    try {
      await api.hygiene.check(job.id, code, checked);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const missing = (j: HkTurnover) =>
    j.checks.filter((c) => c.required && !c.checked).map((c) => c.label);

  return (
    <>
      <div className="page-head">
        <h1>{t('hk.rounds.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <div className="filter-group">
          <label htmlFor="rnd-state">{t('common.state')}</label>
          <select id="rnd-state" value={stateFilter} onChange={(e) => setStateFilter(e.target.value)}>
            <option value="">{t('hk.rounds.allStates')}</option>
            {['dirty', 'in_progress', 'cleaned', 'inspected'].map((s) => (
              <option key={s} value={s}>
                {t(`hk.state.${s}`)}
              </option>
            ))}
          </select>
        </div>
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="rnd-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip
        stats={[
          { value: counts.dirty, label: t('hk.state.dirty') },
          { value: counts.in_progress, label: t('hk.state.in_progress') },
          { value: counts.cleaned, label: t('hk.state.cleaned') },
          { value: counts.inspected, label: t('hk.state.inspected') },
          {
            value: counts.outstanding,
            label: t('hk.rounds.outstandingShort'),
            tone: counts.outstanding > 0 ? 'warn' : 'default',
          },
        ]}
      />

      {jobs.length === 0 ? (
        <div className="card">
          <div className="empty">{t('hk.rounds.empty')}</div>
        </div>
      ) : (
        jobs.map((j) => {
          const expanded = open[j.id] ?? j.state === 'in_progress';
          const gone = missing(j);
          const action = actionFor(j.state);
          return (
            <div className="card hk-job" key={j.id}>
              <div className="hk-job-head">
                <button
                  className="hk-expand ghost"
                  onClick={() => setOpen((o) => ({ ...o, [j.id]: !expanded }))}
                  aria-expanded={expanded}
                >
                  <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={15} />
                  <strong>{j.room_label}</strong>
                  {j.bed_label ? ` · ${j.bed_label}` : ` · ${t('hk.rounds.wholeRoom')}`}
                </button>

                <span className={`hk-state ${j.state}`}>{t(`hk.state.${j.state}`)}</span>
                <span className="hk-kind">{t(`hk.kind.${j.kind}`)}</span>
                <span className="muted">{j.unit_name}</span>

                {j.outstanding > 0 && (
                  <span className="hk-outstanding">
                    {t('hk.rounds.outstanding', { count: j.outstanding })}
                  </span>
                )}
              </div>

              {j.departed_patient && (
                <p className="muted hk-departed">
                  {t('hk.rounds.departed')}: {j.departed_patient}
                </p>
              )}

              {expanded && (
                <ul className="hk-checklist">
                  {j.checks.map((c) => (
                    <li key={c.code} className={c.checked ? 'done' : undefined}>
                      <label>
                        <input
                          type="checkbox"
                          checked={c.checked}
                          disabled={busy === j.id || j.state === 'inspected'}
                          onChange={(e) => void toggle(j, c.code, e.target.checked)}
                        />
                        <span className="hk-item-label">{c.label}</span>
                        {c.required && <span className="hk-required">{t('hk.rounds.required')}</span>}
                        {c.checked && c.checked_by && (
                          <span className="muted hk-by">
                            {c.checked_by} · {new Date(c.checked_at!).toLocaleTimeString()}
                          </span>
                        )}
                      </label>
                    </li>
                  ))}
                </ul>
              )}

              <div className="hk-actions">
                {action === 'start' && (
                  <button
                    disabled={busy === j.id}
                    onClick={() => void run(j.id, () => api.hygiene.start(j.id))}
                  >
                    {t('hk.rounds.start')}
                  </button>
                )}

                {action === 'signoff' && (
                  <button
                    disabled={busy === j.id || gone.length > 0}
                    title={gone.length ? t('hk.rounds.signOffBlocked') : undefined}
                    onClick={() => void run(j.id, () => api.hygiene.cleaned(j.id))}
                  >
                    {t('hk.rounds.signOff')}
                  </button>
                )}

                {action === 'inspect' && (
                  <>
                    <button
                      disabled={busy === j.id}
                      onClick={() => void run(j.id, () => api.hygiene.inspect(j.id, true))}
                    >
                      {t('hk.rounds.inspectPass')}
                    </button>
                    <button
                      className="danger"
                      disabled={busy === j.id}
                      onClick={() => void run(j.id, () => api.hygiene.inspect(j.id, false))}
                    >
                      {t('hk.rounds.inspectFail')}
                    </button>
                  </>
                )}

                {j.state !== 'inspected' && (
                  <button
                    className="ghost"
                    disabled={busy === j.id}
                    onClick={() => void run(j.id, () => api.hygiene.abort(j.id))}
                  >
                    {t('hk.rounds.abort')}
                  </button>
                )}

                {gone.length > 0 && action === 'signoff' && (
                  <span className="hk-missing">{gone.join(', ')}</span>
                )}
              </div>
            </div>
          );
        })
      )}
    </>
  );
}
