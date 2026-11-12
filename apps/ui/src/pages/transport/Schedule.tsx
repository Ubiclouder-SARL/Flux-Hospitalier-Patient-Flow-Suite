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
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';
import { transportInScope } from './scope';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function TransportSchedulePage({ boot }: Props) {
  const { t } = useTranslation();
  const [requests, setRequests] = useState<TransportRequest[]>([]);
  const [scope, setScope] = useState('');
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

  // Scoped before the hour buckets are built, so the timeline and the strip
  // both describe the périmètre rather than the whole hospital.
  const inScope = useMemo(
    () => requests.filter((r) => transportInScope(scope, r, boot)),
    [requests, scope, boot],
  );

  const hours = useMemo(() => {
    const m = new Map<string, TransportRequest[]>();
    for (const r of inScope) {
      const d = new Date(r.scheduled_at);
      const key = `${String(d.getHours()).padStart(2, '0')}:00`;
      const list = m.get(key) ?? [];
      list.push(r);
      m.set(key, list);
    }
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [inScope]);

  const active = inScope.filter((r) =>
    ['requested', 'scheduled', 'en_route'].includes(r.status),
  ).length;

  return (
    <>
      <div className="page-head">
        <h1>{t('transport.schedule.title')}</h1>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="transports" units={exportUnits(scope, boot)} />}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="sch-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip
        stats={[
          { value: inScope.length, label: t('transport.schedule.total') },
          { value: active, label: t('transport.schedule.active') },
          { value: hours.length, label: t('transport.schedule.hours') },
        ]}
      />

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
