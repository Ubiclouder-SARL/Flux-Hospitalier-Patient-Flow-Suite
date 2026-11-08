/**
 * The dispatcher queue.
 *
 * Sorted by minutes-to-pickup, not by who asked first, because the question a
 * dispatcher has at 08:15 is "what is about to be too late", and a request
 * for a 08:30 scan outranks a request for a 16:00 dialysis no matter how
 * long it has been sitting.
 *
 * The refusal reason is shown next to the button rather than only after the
 * click. A 4-seat van already carrying three patients and two companions
 * cannot take this one, and reading that here beats reading it at the loading
 * bay.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, TransportRequest, TransportStatus, VehicleLoad } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';
import { transportInScope } from './scope';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** Transitions offered from each state. Terminal ones offer nothing. */
function nextStatuses(s: TransportStatus): TransportStatus[] {
  if (s === 'requested') return ['cancelled'];
  if (s === 'scheduled') return ['en_route', 'no_show', 'cancelled'];
  if (s === 'en_route') return ['done', 'no_show'];
  return [];
}

export function TransportQueuePage({ boot }: Props) {
  const { t } = useTranslation();
  const [requests, setRequests] = useState<TransportRequest[]>([]);
  const [vehicles, setVehicles] = useState<VehicleLoad[]>([]);
  const [picks, setPicks] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [scope, setScope] = useState('');

  const load = useCallback(async () => {
    try {
      const [r, v] = await Promise.all([
        api.transports.requests({ status: showAll ? undefined : 'requested,scheduled,en_route' }),
        api.transports.vehicles(),
      ]);
      setRequests(r);
      setVehicles(v);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [showAll]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'transports', () => void load(), ['bed.']), () => void load());

  // The scope narrows here rather than at the render, so `late` and
  // `unassigned` — which feed the strip — describe the same set the list
  // shows. A strip computed off the unscoped array would disagree with the
  // rows under it the moment a périmètre is picked.
  const sorted = useMemo(
    () =>
      requests
        .filter((r) => transportInScope(scope, r, boot))
        .sort(
          (a, b) =>
            Number(b.late) - Number(a.late) ||
            a.minutes_to_pickup - b.minutes_to_pickup ||
            new Date(a.scheduled_at).getTime() - new Date(b.scheduled_at).getTime(),
        ),
    [requests, scope, boot],
  );

  const late = sorted.filter((r) => r.late);
  const unassigned = sorted.filter((r) => r.status === 'requested');

  async function assign(r: TransportRequest) {
    const vid = picks[r.id];
    if (!vid) return;
    setBusy(r.id);
    try {
      await api.transports.assign(r.id, vid);
      await load();
    } catch (e) {
      // The capacity refusal lands here. Say what it is rather than leaving
      // the row looking like nothing happened.
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function setStatus(r: TransportRequest, status: TransportStatus) {
    setBusy(r.id);
    try {
      await api.transports.setRequestStatus(r.id, status);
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
        <h1>{t('transport.queue.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="que-scope" />
        <div className="filter-group">
          <label htmlFor="que-closed">{t('transport.queue.showClosed')}</label>
          <span className="filter-check">
            <input
              id="que-closed"
              type="checkbox"
              checked={showAll}
              onChange={(e) => setShowAll(e.target.checked)}
            />
          </span>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip
        stats={[
          { value: unassigned.length, label: t('transport.queue.unassigned') },
          { value: late.length, label: t('transport.queue.late'), tone: late.length > 0 ? 'warn' : 'default' },
          {
            value: sorted.filter((r) => r.status === 'en_route').length,
            label: t('transport.status.en_route'),
          },
        ]}
      />

      {sorted.length === 0 ? (
        <div className="card">
          <div className="empty">{t('transport.queue.empty')}</div>
        </div>
      ) : (
        sorted.map((r) => (
          <div className={`card tp-card ${r.status}${r.late ? ' late-band' : ''}`} key={r.id}>
            <div className="tp-head">
              <span className={`tp-clock${r.late ? ' late' : ''}`}>
                {new Date(r.scheduled_at).toLocaleTimeString(undefined, {
                  hour: '2-digit',
                  minute: '2-digit',
                })}
              </span>
              <span
                className={`tp-countdown${r.late ? ' late' : ''}`}
                title={t('transport.queue.countdownHint')}
              >
                {r.late
                  ? t('transport.queue.overdue', { minutes: Math.abs(r.minutes_to_pickup) })
                  : t('transport.queue.inMinutes', { minutes: r.minutes_to_pickup })}
              </span>
              <strong className="tp-patient">{r.patient_name}</strong>
              <span className={`tp-status ${r.status}`}>{t(`transport.status.${r.status}`)}</span>
            </div>

            <div className="tp-meta">
              <span className="chip">{t(`transport.kind.${r.kind}`)}</span>
              <span className="chip tp-route">
                {r.from_unit ?? '—'} <Icon name="chevron-right" size={12} />{' '}
                {r.to_unit ?? r.destination ?? '—'}
              </span>
              {r.needs_wheelchair && (
                <span className="chip">
                  <Icon name="wheelchair" size={13} /> {t('transport.queue.wheelchair')}
                </span>
              )}
              {r.companion_seats > 0 && (
                <span className="chip companion">
                  <Icon name="family" size={13} /> {t('transport.queue.seats', { count: r.companion_seats })}
                </span>
              )}
              {r.vehicle_label ? (
                <span className="chip">
                  <Icon name="transport" size={13} /> {r.vehicle_label}
                </span>
              ) : (
                <span className="chip unassigned">{t('transport.queue.noVehicle')}</span>
              )}
              {r.crew_name && (
                <span className="chip">
                  <Icon name="users" size={13} /> {r.crew_name}
                </span>
              )}
            </div>

            {r.reason && <p className="tp-detail">{r.reason}</p>}

            {r.status === 'requested' && (
              <div className="tp-assign">
                <select
                  value={picks[r.id] ?? ''}
                  disabled={busy === r.id}
                  onChange={(e) => setPicks((prev) => ({ ...prev, [r.id]: e.target.value }))}
                >
                  <option value="">{t('transport.queue.pickVehicle')}</option>
                  {vehicles.map((v) => (
                    <option key={v.id} value={v.id}>
                      {v.label} · {v.seats} {t('transport.fleet.seats')} · {v.runs}{' '}
                      {t('transport.fleet.runs')}
                    </option>
                  ))}
                </select>
                <button
                  className="primary"
                  disabled={busy === r.id || !picks[r.id]}
                  onClick={() => void assign(r)}
                >
                  {t('transport.queue.assignVehicle')}
                </button>
              </div>
            )}

            {nextStatuses(r.status).length > 0 && (
              <div className="tp-actions">
                {nextStatuses(r.status).map((s) => (
                  <button
                    key={s}
                    className={s === 'cancelled' ? 'ghost' : s === 'done' ? 'primary' : undefined}
                    disabled={busy === r.id}
                    onClick={() => void setStatus(r, s)}
                  >
                    {t(`transport.actions.${s}`)}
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
