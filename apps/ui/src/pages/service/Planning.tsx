/**
 * Weekly provider planning.
 *
 * One row per prestataire, seven day columns: the declared window, how many
 * places are taken, and the appointments themselves. The first column is
 * pinned — the same trick the bed gantt uses — because a week of unnamed
 * rows answers nothing once the grid scrolls sideways.
 *
 * The honesty rule this page is built around: `booked` is the capacity truth
 * and is never scope-filtered, while `listed` is only what the viewer's
 * périmètre exposes. A cell that counted only what you can see would show a
 * half-empty day where the server knows a full one, and a half-empty day is
 * what gets a provider double-booked. So the load fraction always uses
 * `booked`, and every appointment that eats capacity without being shown is
 * counted out loud as "+N hors périmètre".
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useNavigate } from 'react-router-dom';
import { api } from '../../api';
import { PrintButton } from '../../print';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { hospitalClock } from '../../hospitalTime';
import type { Bootstrap, PlanningAppt, PlanningDay, PlanningResponse } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/**
 * Shift a YYYY-MM-DD by whole days. Anchored at local noon so a DST
 * transition cannot roll the result into the neighbouring day — the same
 * reason the rest of the app keeps its day arithmetic away from midnight.
 */
function shiftDays(date: string, days: number): string {
  const d = new Date(`${date}T12:00:00`);
  d.setDate(d.getDate() + days);
  const mm = String(d.getMonth() + 1).padStart(2, '0');
  const dd = String(d.getDate()).padStart(2, '0');
  return `${d.getFullYear()}-${mm}-${dd}`;
}

/**
 * What this viewer may see for one day. The server already trimmed `listed`
 * to the caller's grant; the périmètre picked here trims the view further,
 * never the truth. A null unit is a booking not tied to a ward — it passes
 * rather than vanishing from every scoped view. `booked` is left alone: it
 * is the capacity truth, not a view.
 */
function shownAppts(day: PlanningDay, scope: string, boot: Bootstrap): PlanningAppt[] {
  return day.listed.filter((a) => !a.unit_id || unitInScope(scope, a.unit_id, boot));
}

export function ServicePlanningPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const tz = boot.hospital?.timezone;

  const now = hospitalClock(tz);
  const today = now.date;
  const thisWeek = shiftDays(now.date, -now.weekdayMonday0);

  const [from, setFrom] = useState(thisWeek);
  const [scope, setScope] = useState('');
  const [data, setData] = useState<PlanningResponse | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setBusy(true);
    try {
      setData(await api.services.planning({ from, days: 7 }));
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [from]);

  useEffect(() => {
    void load();
  }, [load]);

  // A booking anywhere in the service, or a bed move that changes who is
  // where, redraws this grid; refetch rather than guess the delta.
  useLive(liveMatcher(boot, 'services', () => void load(), ['booking.', 'bed.']), () => void load());

  const dates = useMemo(() => [0, 1, 2, 3, 4, 5, 6].map((i) => shiftDays(from, i)), [from]);

  const weekLabel = new Date(`${from}T12:00:00`).toLocaleDateString(i18n.language, {
    day: 'numeric',
    month: 'long',
    year: 'numeric',
  });

  // The strip counts what the grid under it actually shows: visible
  // appointments, providers among them, and days the server says are full.
  const totals = useMemo(() => {
    let appts = 0;
    let fullDays = 0;
    const withAppts = new Set<string>();
    for (const p of data?.providers ?? []) {
      for (const d of p.days) {
        const shown = shownAppts(d, scope, boot);
        appts += shown.length;
        if (shown.length > 0) withAppts.add(p.id);
        if (d.open && d.max != null && d.booked >= d.max) fullDays += 1;
      }
    }
    return { appts, providers: withAppts.size, fullDays };
  }, [data, scope, boot]);

  return (
    <>
      <div className="page-head">
        <h1>{t('service.planning.title')}</h1>
        <p className="muted">{t('service.planning.subtitle')}</p>
        <div className="controls">
          <PrintButton
            doc={() => {
              const dayFmt = (iso: string) =>
                new Date(`${iso}T12:00:00`).toLocaleDateString(i18n.language, {
                  weekday: 'short',
                  day: '2-digit',
                  month: '2-digit',
                });
              const providers = (data?.providers ?? [])
                .map((p) => ({
                  p,
                  rows: p.days.flatMap((d) =>
                    shownAppts(d, scope, boot).map((a) => [
                      dayFmt(d.date),
                      a.time,
                      a.patient_name,
                      a.unit_name ?? '—',
                      a.item_label,
                      t(`service.bookingStatus.${a.status}`),
                    ]),
                  ),
                }))
                .filter((x) => x.rows.length > 0);
              return {
                title: t('print.planning.title', 'Planning hebdomadaire des prestataires'),
                subtitle: `${t('service.planning.weekOf', { date: weekLabel })} · ${t('print.planning.appts', { n: totals.appts })}`,
                landscape: true,
                tables: providers.map((x) => ({
                  heading: `${x.p.name} · ${x.p.services.join(', ')}`,
                  columns: [
                    t('common.day'),
                    t('common.time'),
                    t('common.patient'),
                    t('common.unit'),
                    t('print.planning.service', 'Prestation'),
                    t('common.state'),
                  ],
                  rows: x.rows,
                })),
                signature: t('print.planning.signature', 'Coordination'),
              };
            }}
          />
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} busy={busy}>
        <div className="filter-group">
          <label>{t('service.planning.weekOf', { date: weekLabel })}</label>
          <span className="planning-week-nav">
            <button className="ghost" disabled={busy} onClick={() => setFrom(shiftDays(from, -7))}>
              {t('service.planning.prev')}
            </button>
            <button className="ghost" disabled={busy} onClick={() => setFrom(shiftDays(from, 7))}>
              {t('service.planning.next')}
            </button>
            <button className="ghost" disabled={busy || from === thisWeek} onClick={() => setFrom(thisWeek)}>
              {t('service.planning.thisWeek')}
            </button>
          </span>
        </div>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="plan-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {!data && !busy && !error && <p>{t('common.loading')}</p>}

      {data && (
        <SummaryStrip
          stats={[
            { value: totals.appts, label: t('service.bookings.upcoming') },
            { value: totals.providers, label: t('service.bookings.providers') },
            {
              value: totals.fullDays,
              label: t('service.planning.full'),
              tone: 'warn',
              hideWhenZero: true,
            },
          ]}
        />
      )}

      {data && data.providers.length === 0 && (
        <div className="card">
          <div className="empty">{t('service.planning.empty')}</div>
        </div>
      )}

      {data && data.providers.length > 0 && (
        <div className="gantt-wrap">
          <table className="gantt">
            <thead>
              <tr>
                <th className="sticky">{t('service.planning.provider')}</th>
                {dates.map((date, i) => (
                  <th key={date} className={`planning-day${date === today ? ' today' : ''}`}>
                    <div className="planning-day-label">{t(`visit.day.${i}`)}</div>
                    <div>{date.slice(8)}</div>
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {data.providers.map((p) => {
                // Indexed by date so a day the provider never declared is a
                // missing entry, not a zero. Providers with no declared week
                // at all still get a row of closed cells here; the ungated
                // case — no hours, bookings unbounded — is explained on the
                // Providers page, where the editor lives.
                const byDate = new Map(p.days.map((d) => [d.date, d] as const));
                return (
                  <tr key={p.id}>
                    <td className="sticky">
                      <span className="provider-name">{p.name}</span>{' '}
                      <span className={p.kind === 'internal' ? 'chip' : 'chip muted'}>
                        {p.kind === 'internal'
                          ? t('service.providers.kindInternal')
                          : t('service.providers.kindExternal')}
                      </span>{' '}
                      {!p.is_active && (
                        <span className="chip warn">{t('service.planning.retired')}</span>
                      )}
                      {p.services.length > 0 && (
                        <div className="planning-services">
                          {p.services.map((s) => (
                            <span key={s} className="chip">
                              {s}
                            </span>
                          ))}
                        </div>
                      )}
                    </td>
                    {dates.map((date) => {
                      const day = byDate.get(date);
                      const isToday = date === today;
                      if (!day || !day.open) {
                        return (
                          <td key={date} className={`planning-day closed${isToday ? ' today' : ''}`}>
                            {t('service.planning.closed')}
                          </td>
                        );
                      }
                      const shown = shownAppts(day, scope, boot);
                      const full = day.max != null && day.booked >= day.max;
                      // Capacity that is gone but invisible to this viewer.
                      // It gets named, not quietly dropped.
                      const hidden = day.booked - shown.length;
                      return (
                        <td key={date} className={`planning-day${isToday ? ' today' : ''}`}>
                          {day.starts && day.ends && (
                            <div className="planning-window">
                              {t('service.planning.window', { starts: day.starts, ends: day.ends })}
                            </div>
                          )}
                          <div className="planning-load">
                            {day.max != null
                              ? t('service.planning.load', { booked: day.booked, max: day.max })
                              : t('service.planning.unbounded')}
                          </div>
                          {day.max != null &&
                            (full ? (
                              <span className="chip danger">{t('service.planning.full')}</span>
                            ) : (
                              <span className="chip free">
                                {t('service.planning.free', { count: day.max - day.booked })}
                              </span>
                            ))}
                          {shown.length === 0 ? (
                            <div className="muted">{t('service.planning.noAppts')}</div>
                          ) : (
                            <ul className="planning-appts">
                              {shown.map((a) => (
                                <li key={a.id}>
                                  <span className="planning-appt-time">{a.time}</span>{' '}
                                  <span>{a.patient_name}</span>{' '}
                                  {a.unit_name && <span className="chip muted">{a.unit_name}</span>}{' '}
                                  <span className={`tp-status ${a.status}`}>
                                    {t(`service.bookingStatus.${a.status}`)}
                                  </span>
                                </li>
                              ))}
                            </ul>
                          )}
                          {hidden > 0 && (
                            <div>
                              <span className="chip warn">
                                {t('service.planning.outOfScope', { count: hidden })}
                              </span>
                            </div>
                          )}
                          {p.is_active && (
                            <div className="planning-book">
                              <button
                                className="ghost small"
                                onClick={() => navigate(`/services/bookings?date=${date}`)}
                              >
                                {t('service.planning.bookThisDay')}
                              </button>
                            </div>
                          )}
                        </td>
                      );
                    })}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
