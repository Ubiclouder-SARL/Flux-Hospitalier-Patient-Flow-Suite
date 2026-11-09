/**
 * Maintenance wall.
 *
 * What a technical services display has to answer from across the room: what
 * is broken, how badly, and what is overdue. So the board is priority-ordered
 * with the overdue band pinned at the top, and the plan schedule as a strip
 * along the bottom — the two things that generate work.
 *
 * There is no dedicated wall endpoint for this module; the board is assembled
 * from the same two lists the desk pages read. That is deliberate: one fewer
 * query that can disagree with what the operator is looking at.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { BrandMark, instanceLine } from '../../components/BrandMark';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, MaintenancePlan, WorkOrder } from '../../types';

const INTERVALS = [10, 15, 20, 30];

const PRIORITIES = ['urgent', 'high', 'medium', 'low'] as const;

const PRIORITY_COLOR: Record<string, string> = {
  urgent: 'var(--bed-blocked)',
  high: 'var(--bed-occupied)',
  medium: 'var(--bed-cleaning)',
  low: 'var(--text-muted)',
};

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function AssetBoardPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const [orders, setOrders] = useState<WorkOrder[]>([]);
  const [plans, setPlans] = useState<MaintenancePlan[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [playing, setPlaying] = useState(true);
  const [intervalSec, setIntervalSec] = useState(15);
  const [cursor, setCursor] = useState(0);
  const [now, setNow] = useState(() => new Date());
  const [isFs, setIsFs] = useState(false);

  const load = useCallback(async () => {
    try {
      const [o, p] = await Promise.all([
        api.materiel.workorders({ limit: 200 }),
        api.materiel.plans(),
      ]);
      setOrders(o);
      setPlans(p);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'materiel', () => void load(), ['bed.']), () => void load());

  // Grouped by priority so the board reads top-down in severity, overdue first
  // inside each band.
  const bands = useMemo(
    () =>
      PRIORITIES.map((p) => ({
        key: p,
        items: orders
          .filter((o) => o.priority === p)
          .sort(
            (a, b) =>
              Number(b.overdue) - Number(a.overdue) ||
              new Date(a.created_at).getTime() - new Date(b.created_at).getTime(),
          ),
      })).filter((b) => b.items.length > 0),
    [orders],
  );

  const duePlans = useMemo(() => plans.filter((p) => p.due_now && p.is_active), [plans]);

  // Rotating walks the priority bands; with only one band there is nothing to
  // walk and the whole board shows at once.
  const rotate = bands.length > 1;
  useEffect(() => {
    if (!playing || !rotate) return;
    const id = setInterval(() => setCursor((c) => (c + 1) % bands.length), intervalSec * 1000);
    return () => clearInterval(id);
  }, [playing, rotate, bands.length, intervalSec]);

  useEffect(() => {
    if (cursor >= bands.length) setCursor(0);
  }, [bands.length, cursor]);

  useEffect(() => {
    const id = setInterval(() => setNow(new Date()), 1000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    const h = () => setIsFs(!!document.fullscreenElement);
    document.addEventListener('fullscreenchange', h);
    return () => document.removeEventListener('fullscreenchange', h);
  }, []);

  const shown = rotate ? bands.slice(cursor, cursor + 1) : bands;
  const overdueTotal = orders.filter((o) => o.overdue).length;

  return (
    <div className="wall">
      <header className="wall-header">
        <div className="wall-brand">
          <BrandMark
            size="lg"
            fallbackTagline={instanceLine(boot.hospital?.name, t('asset.board.subtitle'))}
          />
        </div>

        <div className="wall-totals">
          {PRIORITIES.map((p) => (
            <span key={p}>
              <b style={{ color: PRIORITY_COLOR[p] }}>{orders.filter((o) => o.priority === p).length}</b>{' '}
              {t(`asset.priority.${p}`)}
            </span>
          ))}
          {overdueTotal > 0 && (
            <span className="wall-overdue">
              <b style={{ color: 'var(--severity-block)' }}>{overdueTotal}</b> {t('asset.board.overdue')}
            </span>
          )}
        </div>

        <div className="wall-controls">
          {rotate && (
            <>
              <button onClick={() => setPlaying((p) => !p)}>
                {playing ? t('wall.pause') : t('wall.play')}
              </button>
              <select
                value={intervalSec}
                onChange={(e) => setIntervalSec(Number(e.target.value))}
                title={t('wall.rotateEvery')}
              >
                {INTERVALS.map((s) => (
                  <option key={s} value={s}>
                    {s}s
                  </option>
                ))}
              </select>
            </>
          )}
          <button
            onClick={() =>
              document.fullscreenElement
                ? void document.exitFullscreen?.()
                : void document.documentElement.requestFullscreen?.()
            }
          >
            {isFs ? t('wall.exitFullscreen') : t('wall.fullscreen')}
          </button>
          <button className="ghost" onClick={() => navigate('/materiel/workorders')}>
            {t('wall.exit')}
          </button>
        </div>

        <div className="wall-clock">
          {now.toLocaleTimeString(i18n.language, {
            hour: '2-digit',
            minute: '2-digit',
            second: '2-digit',
          })}
        </div>
      </header>

      {error && <div className="wall-error">{error}</div>}

      {shown.length === 0 && !error ? (
        <div className="wall-empty">{t('asset.board.empty')}</div>
      ) : (
        <div className="wall-body">
          {shown.map((band) => (
            <section className="wo-band" key={band.key}>
              <div className="wall-unit-head">
                <h2 style={{ color: PRIORITY_COLOR[band.key] }}>{t(`asset.priority.${band.key}`)}</h2>
                <span className="tally">
                  {t('asset.board.jobCount', { count: band.items.length })}
                </span>
              </div>
              <div className="wo-wall-list">
                {band.items.map((o) => (
                  <div className={`wo-wall-item${o.overdue ? ' overdue' : ''}`} key={o.id}>
                    <div className="wo-wall-title">
                      {o.overdue && <Icon name="warn" size={16} />}
                      {o.title}
                    </div>
                    <div className="wo-wall-meta">
                      {o.asset_label && <span className="chip">{o.asset_label}</span>}
                      {o.unit_name && <span className="chip">{o.unit_name}</span>}
                      {o.bed_label && <span className="chip">{o.bed_label}</span>}
                      <span className="chip">{t(`asset.orderStatus.${o.status}`)}</span>
                      <span className="chip">
                        {o.assigned_name ?? t('asset.workorders.unassigned')}
                      </span>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          ))}

          {duePlans.length > 0 && (
            <section className="plan-strip">
              <div className="plan-strip-head">{t('asset.board.plansDue')}</div>
              <div className="plan-strip-items">
                {duePlans.map((p) => (
                  <span className="chip plan-chip" key={p.id}>
                    <Icon name="calendar-long" size={13} /> {p.title}{' '}
                    <em>{t('asset.plans.covers', { count: p.covers })}</em>
                  </span>
                ))}
              </div>
            </section>
          )}
        </div>
      )}

      {rotate && (
        <footer className="wall-footer">
          <div className="wall-dots">
            {bands.map((b, i) => (
              <button
                key={b.key}
                className={`dot${i === cursor ? ' active' : ''}`}
                style={{ background: PRIORITY_COLOR[b.key] }}
                onClick={() => {
                  setCursor(i);
                  setPlaying(false);
                }}
                title={t(`asset.priority.${b.key}`)}
                aria-label={t(`asset.priority.${b.key}`)}
              />
            ))}
          </div>
          <div className="wall-progress">{`${cursor + 1} / ${bands.length}`}</div>
        </footer>
      )}
    </div>
  );
}
