/**
 * The day's transport schedule.
 *
 * Grouped by hour rather than listed, because a dispatcher planning an
 * afternoon reads it as a timeline: three runs at 09:00, nothing at 10:00,
 * four at 11:00. The gaps are as informative as the clusters — a 14:00 block
 * with two vans out and six runs is the conversation to have before 14:00.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, TransportRequest } from '../../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function TransportSchedulePage({ boot }: Props) {
  const { t } = useTranslation();
  const [requests, setRequests] = useState<TransportRequest[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setRequests(await api.transports.requests({ limit: 300 }));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'transports', () => void load(), ['bed.']), () => void load());

  const hours = useMemo(() => {
    const m = new Map<string, TransportRequest[]>();
    for (const r of requests) {
      const d = new Date(r.scheduled_at);
      const key = `${String(d.getHours()).padStart(2, '0')}:00`;
      const list = m.get(key) ?? [];
      list.push(r);
      m.set(key, list);
    }
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [requests]);

  const active = requests.filter((r) =>
    ['requested', 'scheduled', 'en_route'].includes(r.status),
  ).length;

  return (
    <>
      <div className="page-head">
        <h1>{t('transport.schedule.title')}</h1>
        <div className="controls">
          <button onClick={() => void load()}>{t('common.retry')}</button>
        </div>
      </div>

      {error && <p className="error-text">{error}</p>}

      <div className="meal-summary">
        <span className="meal-stat">
          <b>{requests.length}</b> {t('transport.schedule.total')}
        </span>
        <span className="meal-stat">
          <b>{active}</b> {t('transport.schedule.active')}
        </span>
        <span className="meal-stat">
          <b>{hours.length}</b> {t('transport.schedule.hours')}
        </span>
      </div>

      {hours.length === 0 ? (
        <div className="card">
          <div className="empty">{t('transport.schedule.empty')}</div>
        </div>
      ) : (
        <div className="card">
          {hours.map(([hour, rows]) => (
            <section className="tp-hour" key={hour}>
              <div className="tp-hour-head">
                <span className="tp-hour-label">{hour}</span>
                <span className="tally">{t('transport.schedule.runCount', { count: rows.length })}</span>
              </div>
              <div className="tp-hour-rows">
                {rows
                  .sort((a, b) => new Date(a.scheduled_at).getTime() - new Date(b.scheduled_at).getTime())
                  .map((r) => (
                    <div className={`tp-row ${r.status}${r.late ? ' late' : ''}`} key={r.id}>
                      <span className="tp-row-time">
                        {new Date(r.scheduled_at).toLocaleTimeString(undefined, {
                          hour: '2-digit',
                          minute: '2-digit',
                        })}
                      </span>
                      <span className="tp-row-patient">{r.patient_name}</span>
                      <span className="chip">{t(`transport.kind.${r.kind}`)}</span>
                      <span className="chip tp-route">
                        {r.from_unit ?? '—'} <Icon name="chevron-right" size={12} />{' '}
                        {r.to_unit ?? r.destination ?? '—'}
                      </span>
                      {r.companion_seats > 0 && (
                        <span className="chip companion">
                          <Icon name="family" size={13} /> {r.companion_seats}
                        </span>
                      )}
                      <span className="chip tp-vehicle">
                        {r.vehicle_label ?? t('transport.queue.noVehicle')}
                      </span>
                      <span className={`tp-status ${r.status}`}>{t(`transport.status.${r.status}`)}</span>
                    </div>
                  ))}
              </div>
            </section>
          ))}
        </div>
      )}
    </>
  );
}
