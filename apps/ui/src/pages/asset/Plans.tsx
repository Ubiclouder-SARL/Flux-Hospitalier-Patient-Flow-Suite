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
import type { Asset, Bootstrap, MaintenancePlan } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import { ScopePicker, unitInScope } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function AssetPlansPage({ boot }: Props) {
  const { t } = useTranslation();
  const [plans, setPlans] = useState<MaintenancePlan[]>([]);
  const [assets, setAssets] = useState<Asset[]>([]);
  const [scope, setScope] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      // The register comes along because a plan owns no périmètre: it is a
      // rule over a kind, and whether it touches a building is a fact about
      // where that kind happens to live. 2000 rather than the register's 300
      // so a big hospital's coverage is not silently truncated.
      const [p, a] = await Promise.all([
        api.materiel.plans(),
        api.materiel.assets({ limit: 2000 }),
      ]);
      setPlans(p);
      setAssets(a);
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

  // A plan concerns the chosen périmètre when it covers something inside it:
  // a pinned plan through its own asset, a kind plan through any live asset of
  // that kind. The `covers` chip stays the server's global number below,
  // because the run button still fires hospital-wide — a narrowed chip would
  // promise a smaller blast radius than the button actually delivers.
  const visible = useMemo(() => {
    if (!scope) return sorted;
    return sorted.filter((p) =>
      p.asset_id
        ? assets.some((a) => a.id === p.asset_id && unitInScope(scope, a.unit_id, boot))
        : assets.some(
            (a) =>
              a.kind === p.asset_kind &&
              a.status !== 'retired' &&
              unitInScope(scope, a.unit_id, boot),
          ),
    );
  }, [sorted, scope, assets, boot]);

  const counts = useMemo(() => {
    const c = { due: 0, active: 0, paused: 0 };
    for (const p of visible) {
      if (!p.is_active) c.paused += 1;
      else {
        c.active += 1;
        if (p.due_now) c.due += 1;
      }
    }
    return c;
  }, [visible]);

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

  return (
    <>
      <div className="page-head">
        <h1>{t('asset.plans.title')}</h1>
        <div className="controls">
          {counts.due > 0 && (
            <span className="wo-overdue">{t('asset.plans.dueToday', { count: counts.due })}</span>
          )}
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="maintenance_plans" />}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="plan-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <SummaryStrip
        stats={[
          {
            value: counts.due,
            label: t('asset.plans.dueNow'),
            tone: counts.due > 0 ? 'warn' : 'default',
          },
          { value: counts.active, label: t('asset.plans.active') },
          { value: counts.paused, label: t('asset.plans.paused') },
        ]}
      />

      {visible.length === 0 ? (
        <div className="card">
          <div className="empty">{t('asset.plans.empty')}</div>
        </div>
      ) : (
        visible.map((p) => (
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
