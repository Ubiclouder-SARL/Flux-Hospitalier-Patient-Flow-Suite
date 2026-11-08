/**
 * Preventive maintenance plans.
 *
 * A plan is a rule — "every X-day interval, every asset of this kind gets a
 * work order". Running one is the only way orders get created here, so the
 * screen that matters is the one that says which plans are due *today* and how
 * many assets each would touch.
 *
 * `covers` is shown before the run, not after. Someone about to press a button
 * that generates work for forty pieces of equipment should be able to see that
 * it was supposed to be four.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import type { Bootstrap, MaintenancePlan } from '../../types';
import { FilterBar } from '../../components/FilterBar';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function AssetPlansPage({ boot }: Props) {
  const { t } = useTranslation();
  const [plans, setPlans] = useState<MaintenancePlan[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setPlans(await api.materiel.plans());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'materiel', () => void load()), () => void load());

  // Due plans first; inactive ones last so the live schedule reads cleanly.
  const sorted = useMemo(
    () =>
      [...plans].sort(
        (a, b) =>
          Number(b.due_now) - Number(a.due_now) ||
          Number(b.is_active) - Number(a.is_active) ||
          new Date(a.next_due_at).getTime() - new Date(b.next_due_at).getTime(),
      ),
    [plans],
  );

  async function run(p: MaintenancePlan) {
    setBusy(p.id);
    try {
      const res = await api.materiel.runPlan(p.id);
      setNote(t('asset.plans.ran', { title: p.title, count: res.created }));
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function toggle(p: MaintenancePlan) {
    setBusy(p.id);
    try {
      await api.materiel.togglePlan(p.id);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const dueCount = plans.filter((p) => p.due_now && p.is_active).length;

  return (
    <>
      <div className="page-head">
        <h1>{t('asset.plans.title')}</h1>
        <div className="controls">
          {dueCount > 0 && (
            <span className="wo-overdue">{t('asset.plans.dueToday', { count: dueCount })}</span>
          )}
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} />

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      {sorted.length === 0 ? (
        <div className="card">
          <div className="empty">{t('asset.plans.empty')}</div>
        </div>
      ) : (
        sorted.map((p) => (
          <div className={`card plan-card${p.due_now && p.is_active ? ' due' : ''}${p.is_active ? '' : ' paused'}`} key={p.id}>
            <div className="plan-head">
              <strong>{p.title}</strong>
              <span className="chip">{p.asset_kind}</span>
              <span className="chip">
                {t('asset.plans.everyDays', { days: p.interval_days })}
              </span>
              {p.assign_role && <span className="chip">{p.assign_role}</span>}
              <span className={`plan-state ${p.is_active ? 'active' : 'paused'}`}>
                {t(p.is_active ? 'asset.plans.active' : 'asset.plans.paused')}
              </span>
              {p.due_now && p.is_active && (
                <span className="wo-overdue">{t('asset.plans.dueNow')}</span>
              )}
            </div>

            <div className="plan-meta">
              <span className="muted">
                {t('asset.plans.lastDone')}: {p.last_done_at ? new Date(p.last_done_at).toLocaleString() : '—'}
              </span>
              <span className={p.due_now ? 'late' : 'muted'}>
                {t('asset.plans.nextDue')}: {new Date(p.next_due_at).toLocaleString()}
              </span>
              {/* The blast radius, stated before the button is pressed. */}
              <span className="chip">
                {t('asset.plans.covers', { count: p.covers })}
              </span>
            </div>

            <div className="plan-actions">
              <button
                className="primary"
                disabled={busy === p.id || !p.is_active || p.covers === 0}
                title={
                  !p.is_active
                    ? t('asset.plans.pausedHint')
                    : p.covers === 0
                      ? t('asset.plans.nothingToCover')
                      : undefined
                }
                onClick={() => void run(p)}
              >
                {t('asset.plans.runNow')}
              </button>
              <button className="ghost" disabled={busy === p.id} onClick={() => void toggle(p)}>
                {t(p.is_active ? 'asset.plans.pause' : 'asset.plans.activate')}
              </button>
            </div>
          </div>
        ))
      )}
    </>
  );
}
