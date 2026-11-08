/**
 * Work orders — the technical services worklist.
 *
 * Ordered by priority rather than arrival, because a broken rail beats a noisy
 * door lock no matter who called first. Overdue orders float to the top of their
 * priority band.
 *
 * Closing an order is the thing that gives a bed back: the Verrou the order
 * laid lifts on `done` and `cancelled` and on nothing else. The response tells
 * us which bed that freed, so the button says what actually happened instead of
 * just disappearing.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, scopeUnitIds } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Bootstrap, WorkOrder, WorkOrderStatus } from '../../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** Highest first — the order the crew should read the list in. */
const PRIORITY_RANK: Record<string, number> = { urgent: 0, high: 1, medium: 2, low: 3 };

/** Transitions offered from each state. `done`/`cancelled` are terminal. */
function nextStates(s: WorkOrderStatus): WorkOrderStatus[] {
  if (s === 'open') return ['in_progress', 'blocked', 'cancelled'];
  if (s === 'in_progress') return ['blocked', 'done', 'cancelled'];
  if (s === 'blocked') return ['in_progress', 'cancelled'];
  return [];
}

export function AssetWorkordersPage({ boot }: Props) {
  const { t } = useTranslation();
  const [orders, setOrders] = useState<WorkOrder[]>([]);
  const [statusFilter, setStatusFilter] = useState('');
  const [priorityFilter, setPriorityFilter] = useState('');
  const [unitFilter, setUnitFilter] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [released, setReleased] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setOrders(
        await api.materiel.workorders({
          status: statusFilter || undefined,
          priority: priorityFilter || undefined,
          units: unitFilter ? scopeUnitIds(unitFilter, boot).join(',') : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [statusFilter, priorityFilter, unitFilter, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'materiel', () => void load(), ['bed.']), () => void load());

  /**
   * The strip counts the orders actually on screen, so it agrees with the
   * list under it. Overdue gets the warning because it is the one that is
   * already late rather than merely open.
   */
  const counts = useMemo(() => {
    const c = { open: 0, in_progress: 0, blocked: 0, overdue: 0 };
    for (const o of orders) {
      if (o.status === 'open') c.open += 1;
      else if (o.status === 'in_progress') c.in_progress += 1;
      else if (o.status === 'blocked') c.blocked += 1;
      if (o.overdue) c.overdue += 1;
    }
    return c;
  }, [orders]);

  const sorted = useMemo(
    () =>
      [...orders].sort(
        (a, b) =>
          Number(b.overdue) - Number(a.overdue) ||
          (PRIORITY_RANK[a.priority] ?? 9) - (PRIORITY_RANK[b.priority] ?? 9) ||
          new Date(a.created_at).getTime() - new Date(b.created_at).getTime(),
      ),
    [orders],
  );

  async function setStatus(o: WorkOrder, status: WorkOrderStatus) {
    setBusy(o.id);
    try {
      const res = await api.materiel.setWorkorderStatus(o.id, status);
      // Say which bed came back, so the close is visibly the thing that did it.
      setReleased(
        res.released_bed
          ? t('asset.workorders.releasedBed', { bed: o.bed_label ?? res.released_bed })
          : null,
      );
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
        <h1>{t('asset.workorders.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <div className="filter-group">
          <label htmlFor="wo-state">{t('common.state')}</label>
          <select id="wo-state" value={statusFilter} onChange={(e) => setStatusFilter(e.target.value)}>
            <option value="">{t('asset.workorders.openStates')}</option>
            {['open', 'in_progress', 'blocked', 'done', 'cancelled'].map((s) => (
              <option key={s} value={s}>
                {t(`asset.orderStatus.${s}`)}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="wo-priority">{t('common.priority')}</label>
          <select
            id="wo-priority"
            value={priorityFilter}
            onChange={(e) => setPriorityFilter(e.target.value)}
          >
            <option value="">{t('asset.workorders.allPriorities')}</option>
            {['urgent', 'high', 'medium', 'low'].map((p) => (
              <option key={p} value={p}>
                {t(`asset.priority.${p}`)}
              </option>
            ))}
          </select>
        </div>
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="wo-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {released && <p className="save-note">{released}</p>}

      <SummaryStrip
        stats={[
          { value: counts.open, label: t('asset.orderStatus.open') },
          { value: counts.in_progress, label: t('asset.orderStatus.in_progress') },
          {
            value: counts.blocked,
            label: t('asset.orderStatus.blocked'),
            tone: counts.blocked > 0 ? 'warn' : 'default',
          },
          {
            value: counts.overdue,
            label: t('asset.workorders.overdueCount'),
            tone: counts.overdue > 0 ? 'warn' : 'default',
          },
        ]}
      />

      {sorted.length === 0 ? (
        <div className="card">
          <div className="empty">{t('asset.workorders.empty')}</div>
        </div>
      ) : (
        sorted.map((o) => (
          <div className={`card wo-card ${o.priority}`} key={o.id}>
            <div className="wo-head">
              <span className={`wo-priority ${o.priority}`}>{t(`asset.priority.${o.priority}`)}</span>
              <strong className="wo-title">{o.title}</strong>
              <span className={`wo-status ${o.status}`}>{t(`asset.orderStatus.${o.status}`)}</span>
              {o.overdue && (
                <span className="wo-overdue">
                  <Icon name="warn" size={13} /> {t('asset.workorders.overdue')}
                </span>
              )}
            </div>

            <div className="wo-meta">
              {o.asset_label && (
                <span className="chip">
                  <Icon name="asset" size={13} /> {o.asset_label}
                  {o.asset_kind ? ` · ${o.asset_kind}` : ''}
                </span>
              )}
              {!o.asset_label && o.target_label && (
                <span className="chip">{o.target_label}</span>
              )}
              {o.unit_name && <span className="chip">{o.unit_name}</span>}
              {o.bed_label && <span className="chip">{o.bed_label}</span>}
              <span className="chip">
                {t(`asset.orderKind.${o.kind}`)}
              </span>
              {o.assigned_name ? (
                <span className="chip">
                  <Icon name="users" size={13} /> {o.assigned_name}
                </span>
              ) : (
                <span className="chip unassigned">{t('asset.workorders.unassigned')}</span>
              )}
              {o.reported_by && (
                <span className="muted wo-reported">
                  {t('asset.workorders.reportedBy')}: {o.reported_by}
                </span>
              )}
              {o.due_at && (
                <span className={`muted wo-due${o.overdue ? ' late' : ''}`}>
                  {t('asset.workorders.due')}: {new Date(o.due_at).toLocaleString()}
                </span>
              )}
            </div>

            {o.detail && <p className="wo-detail">{o.detail}</p>}

            {nextStates(o.status).length > 0 && (
              <div className="wo-actions">
                {nextStates(o.status).map((s) => (
                  <button
                    key={s}
                    className={s === 'cancelled' ? 'ghost' : s === 'done' ? 'primary' : undefined}
                    disabled={busy === o.id}
                    onClick={() => void setStatus(o, s)}
                  >
                    {t(`asset.workorders.to.${s}`)}
                  </button>
                ))}
              </div>
            )}
          </div>
        ))
      )}
    </>
  );
}
