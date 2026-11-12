/**
 * Capacité & prévision — a forward projection over Lits.
 *
 * This is a **view, not a module**. It adds no tables and no model: every
 * number is the same bed-state derivation the cockpit already uses, evaluated
 * at a future instant. That is the whole reason it can be trusted to agree
 * with the board.
 *
 * The design constraint that shaped it is that a forecast is read in seconds by
 * someone deciding where to send an ambulance. So the answer is the day strip,
 * and the honesty is the `never_frees` count: a ward showing 0 free beds is a
 * very different problem depending on whether those beds have a discharge date
 * or not. Showing the first without the second sends the reader to the wrong
 * person.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import type { Bootstrap, ForecastResponse, ForecastUnit } from '../types';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, scopeUnitIds, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/**
 * The seven bed states, in the order they stack in the bar.
 *
 * Three names per state, and they genuinely differ:
 *  - `field` is the `ForecastUnit` property,
 *  - `token` is what `BedState::token()` emits and therefore what the i18n
 *    keys are named after (`buffer`, `out-of-service`),
 *  - `css` is the colour family in the stylesheet (`buffered`, not `buffer`).
 *
 * Collapsing these into one name is how a segment ends up rendering with a
 * missing CSS var — transparent, counted, and invisible.
 */
const STATES: { field: keyof ForecastUnit; token: string; css: string }[] = [
  { field: 'free', token: 'free', css: 'free' },
  { field: 'occupied', token: 'occupied', css: 'occupied' },
  { field: 'reserved', token: 'reserved', css: 'reserved' },
  { field: 'cleaning', token: 'cleaning', css: 'cleaning' },
  { field: 'blocked', token: 'blocked', css: 'blocked' },
  { field: 'buffered', token: 'buffer', css: 'buffered' },
  { field: 'out_of_service', token: 'out-of-service', css: 'out-of-service' },
];

const DAY_CHOICES = [3, 7, 14];

export function ForecastPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const [days, setDays] = useState(7);
  const [hour, setHour] = useState(14);
  const [scope, setScope] = useState('');
  const [data, setData] = useState<ForecastResponse | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      // The scope expands to its unit ids server-side, so the projection
      // counts only the wards in view. An empty scope sends nothing, which
      // the endpoint reads as "every unit" rather than "none".
      setData(
        await api.forecast({
          days,
          at: hour,
          units: scope ? scopeUnitIds(scope, boot).join(',') : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [days, hour, scope, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  /**
   * Weekday and date rendered in the hospital's zone, not the browser's.
   *
   * `Intl` with an explicit timeZone is the only way to get this right: the
   * naive `new Date(iso).toLocaleDateString()` reads the instant in the
   * *viewer's* zone, so a board in Paris opened from a laptop in Montreal
   * labels every day one day early.
   */
  const fmt = useMemo(
    () =>
      new Intl.DateTimeFormat(i18n.language, {
        weekday: 'short',
        day: '2-digit',
        month: '2-digit',
        timeZone: data?.timezone ?? 'UTC',
      }),
    [i18n.language, data?.timezone],
  );

  const stuckByUnit = useMemo(() => {
    const m = new Map<string, number>();
    for (const s of data?.stuck ?? []) m.set(s.unit_id, (m.get(s.unit_id) ?? 0) + 1);
    return m;
  }, [data]);

  return (
    <>
      <div className="page-head">
        <h1>{t('forecast.title')}</h1>
        {data && (
          <span className="forecast-clock" title={t('forecast.timezoneHint')}>
            {data.timezone} · {String(data.at_hour).padStart(2, '0')}:00
          </span>
        )}
      </div>

      {error && <p className="error-text">{error}</p>}

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="stays" units={exportUnits(scope, boot)} />}
      >
        <div className="filter-group">
          <label htmlFor="fc-horizon">{t('forecast.horizon')}</label>
          <select id="fc-horizon" value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {DAY_CHOICES.map((d) => (
              <option key={d} value={d}>
                {d}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="fc-hour">{t('forecast.probeHour')}</label>
          <select id="fc-hour" value={hour} onChange={(e) => setHour(Number(e.target.value))}>
            {Array.from({ length: 24 }, (_, h) => (
              <option key={h} value={h}>
                {String(h).padStart(2, '0')}:00
              </option>
            ))}
          </select>
        </div>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="fc-scope" />
      </FilterBar>

      <p className="muted forecast-note">{t('forecast.isAView')}</p>

      {data && (
        <div className="forecast-strip" role="list">
          {data.days.map((day) => {
            const never = day.units.reduce((s, u) => s + u.never_frees, 0);
            const tight = day.total_beds > 0 && day.total_free / day.total_beds < 0.05;
            return (
              <div
                key={day.date}
                role="listitem"
                className={`forecast-day${day.is_today ? ' today' : ''}${tight ? ' tight' : ''}`}
              >
                <div className="forecast-day-head">
                  <strong>{fmt.format(new Date(day.instant)).replace(/,/, '')}</strong>
                  {day.is_today && <span className="forecast-tag">{t('forecast.today')}</span>}
                </div>
                <div className="forecast-day-count">
                  <span className="forecast-big">{day.total_free}</span>
                  <span className="muted">/{day.total_beds}</span>
                </div>
                <div className="forecast-bar" aria-hidden="true">
                  {STATES.map((s) => {
                    const n = day.units.reduce((acc, u) => acc + (u[s.field] as number), 0);
                    if (!n) return null;
                    return (
                      <span
                        key={s.field}
                        className="forecast-seg"
                        style={{
                          flexGrow: n,
                          background: `var(--bed-${s.css})`,
                        }}
                        title={`${t(`bedState.${s.token}`)}: ${n}`}
                      />
                    );
                  })}
                </div>
                {never > 0 && (
                  <div className="forecast-stuck-hint" title={t('forecast.neverFreesHint')}>
                    {t('forecast.neverFrees', { count: never })}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}

      {data && data.days.length > 0 && (
        <div className="card">
          <h2>{t('forecast.byUnitTitle')}</h2>
          <div className="table-scroll">
            <table className="forecast-matrix">
              <thead>
                <tr>
                  <th>{t('cockpit.filterUnit')}</th>
                  {data.days.map((d) => (
                    <th key={d.date} className={d.is_today ? 'today' : ''}>
                      {fmt.format(new Date(d.instant)).replace(/,/, '')}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {data.days[0].units.map((u0) => {
                  const unit = u0;
                  const stuck = stuckByUnit.get(unit.unit_id) ?? 0;
                  return (
                    <tr key={unit.unit_id}>
                      <td>
                        {unit.unit_name}
                        {stuck > 0 && (
                          <span className="forecast-unit-stuck" title={t('forecast.neverFreesHint')}>
                            {' '}
                            · {t('forecast.neverFrees', { count: stuck })}
                          </span>
                        )}
                      </td>
                      {data.days.map((day) => {
                        const u = day.units.find((x) => x.unit_id === unit.unit_id);
                        if (!u) return <td key={day.date} className="muted">—</td>;
                        return (
                          <td
                            key={day.date}
                            className={`forecast-cell ${cellTone(u)}`}
                            title={cellTitle(t, u)}
                          >
                            {u.free}
                            {u.never_frees > 0 && (
                              <span className="forecast-cell-stuck">{u.never_frees}</span>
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
        </div>
      )}

      {data && data.stuck.length > 0 && (
        <div className="card forecast-stuck-card">
          <h2>{t('forecast.stuckTitle', { count: data.stuck.length })}</h2>
          <p className="muted">{t('forecast.stuckExplain')}</p>
          <table>
            <thead>
              <tr>
                <th>{t('forecast.stuckBed')}</th>
                <th>{t('common.of')}</th>
                <th>{t('forecast.stuckState')}</th>
                <th>{t('forecast.stuckCause')}</th>
              </tr>
            </thead>
            <tbody>
              {data.stuck.map((s) => (
                <tr key={s.bed_id}>
                  <td>{s.bed_label}</td>
                  <td className="muted">
                    {s.room_label} · {s.unit_name}
                  </td>
                  <td>{t(`bedState.${s.state}`, s.state)}</td>
                  <td>
                    <span className={`forecast-cause ${s.cause}`}>
                      {t(`forecast.cause.${s.cause}`, s.cause)}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}

/** Green / amber / red by how much of the unit is actually free. */
function cellTone(u: ForecastUnit): string {
  if (u.total === 0) return 'empty';
  const ratio = u.free / u.total;
  if (ratio >= 0.2) return 'ok';
  if (ratio >= 0.05) return 'tight';
  return 'full';
}

function cellTitle(
  t: (k: string, o?: Record<string, unknown>) => string,
  u: ForecastUnit,
): string {
  // Built from STATES rather than written out, so the tooltip can never drift
  // from what the bar actually shows.
  const parts = STATES.filter((s) => (u[s.field] as number) > 0).map(
    (s) => `${t(`bedState.${s.token}`)}: ${u[s.field]}`,
  );
  if (u.never_frees > 0) parts.push(t('forecast.neverFreesHint'));
  return parts.join(' · ');
}
