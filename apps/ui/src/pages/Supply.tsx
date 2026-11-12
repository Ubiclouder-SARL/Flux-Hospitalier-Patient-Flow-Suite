/**
 * The offer, listed rather than counted.
 *
 * Capacité answers "how many beds on Thursday". This answers the question a
 * coordinator asks when a request carries specifications — "which beds, and
 * what does each look like" — so a demand with `accessible, quiet` can be put
 * against a concrete room instead of an abstract number.
 *
 * The two modes are the whole point. With no end date this says "free at this
 * instant", which is what you ask when the person is in the corridor. With an
 * end date it says "free for the entire period", which is the only answer that
 * is any use for a request that will last several days. A bed free at 14:00
 * but taken the next morning is an offer for neither question if the two are
 * quietly merged, so the mode is named on the screen.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, scopeUnitIds, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';
import { SummaryStrip } from '../components/SummaryStrip';
import { hospitalClock } from '../hospitalTime';
import type { Bootstrap, SupplyResponse } from '../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** The nine room attributes, in the order a room form lists them. */
const ATTRS = [
  'single',
  'private_bath',
  'window',
  'quiet',
  'near_nurses_base',
  'accessible',
  'bariatric',
  'isolation',
  'monitored',
] as const;

/** The blocking codes the server can return in window mode. */
const BLOCK_LABEL: Record<string, string> = {
  occupied: 'supply.blockedOccupied',
  blocked: 'supply.blockedBlocked',
  room_full: 'supply.blockedFull',
  unknown: 'supply.blockedUnknown',
};

export function SupplyPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const clock = useMemo(() => hospitalClock(tz), [tz]);

  const [date, setDate] = useState(clock.date);
  const [hour, setHour] = useState(clock.hour);
  const [until, setUntil] = useState('');
  const [scope, setScope] = useState('');
  const [required, setRequired] = useState<Set<string>>(() => new Set());
  const [data, setData] = useState<SupplyResponse | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setData(
        await api.forecastSupply({
          date,
          at: hour,
          until: until || undefined,
          units: scope ? scopeUnitIds(scope, boot).join(',') : undefined,
          attrs: required.size > 0 ? [...required].join(',') : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [date, hour, until, scope, required, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  // Beds and requests move together: a new admission, a discharge, a block or
  // a housekeeping release all change what is on offer.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  function toggleAttr(name: string) {
    setRequired((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  }

  const beds = data?.beds ?? [];
  const assignable = beds.filter((b) => b.assignable).length;
  const isWindow = !!data?.until;
  // What the filter is hiding, biggest first. Reported even when the list is
  // empty, because an empty list with no explanation is the screen's worst
  // answer: it leaves the user guessing whether to wait or to relax a criterion.
  const nearMiss = Object.entries(data?.near_miss ?? {}).sort((a, b) => b[1] - a[1]);

  return (
    <>
      <div className="page-head">
        <h1>{t('supply.title')}</h1>
        <div className="controls">
          <span className="chip">
            {isWindow ? t('supply.modeWindow') : t('supply.modeInstant')}
          </span>
          <button onClick={() => void load()}>{t('common.retry')}</button>
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="beds" units={exportUnits(scope, boot)} />}
      >
        <div className="filter-group">
          <label htmlFor="sup-date">{t('common.date')}</label>
          <input
            id="sup-date"
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="sup-hour">{t('common.time')}</label>
          <select id="sup-hour" value={hour} onChange={(e) => setHour(Number(e.target.value))}>
            {Array.from({ length: 24 }, (_, h) => (
              <option key={h} value={h}>
                {String(h).padStart(2, '0')}:00
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="sup-until">{t('supply.until')}</label>
          <input
            id="sup-until"
            type="date"
            value={until}
            min={date}
            onChange={(e) => setUntil(e.target.value)}
          />
        </div>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="sup-scope" />
      </FilterBar>

      <div className="card">
        <h2>{t('supply.attributes')}</h2>
        <div className="row wrap">
          {ATTRS.map((a) => (
            <label key={a} className="checkbox-line">
              <input
                type="checkbox"
                checked={required.has(a)}
                onChange={() => toggleAttr(a)}
              />
              {t(`roomAttr.${a}`)}
            </label>
          ))}
        </div>
      </div>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip
        stats={[
          { value: beds.length, label: t('supply.total') },
          {
            value: assignable,
            label: t('supply.available'),
            tone: assignable === 0 ? 'warn' : 'default',
          },
        ]}
      />

      <p className="muted">
        {isWindow ? t('supply.windowHint') : t('supply.instantHint')}
      </p>

      <div className="card">
        {beds.length === 0 ? (
          <div className="empty">
            <p>{t('supply.noBeds')}</p>
            {nearMiss.length > 0 && (
              <>
                <p>{t('supply.nearMissLead')}</p>
                <ul style={{ listStyle: 'none', padding: 0 }}>
                  {nearMiss.map(([attr, n]) => (
                    <li key={attr} style={{ marginTop: '0.3rem' }}>
                      <button onClick={() => toggleAttr(attr)}>
                        {t('supply.nearMiss', { attr: t(`roomAttr.${attr}`), n })}
                      </button>
                    </li>
                  ))}
                </ul>
              </>
            )}
            {required.size > 0 && nearMiss.length === 0 && (
              <p className="muted">{t('supply.noNearMiss')}</p>
            )}
          </div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('common.bed')}</th>
                <th>{t('common.room')}</th>
                <th>{t('common.unit')}</th>
                <th>{t('supply.grade')}</th>
                <th>{t('supply.attrs')}</th>
                <th>{t('supply.state')}</th>
                <th aria-label={t('supply.available')} />
              </tr>
            </thead>
            <tbody>
              {beds.map((b) => (
                <tr key={b.bed_id} className={b.assignable ? undefined : 'muted'}>
                  <td>
                    <strong>{b.bed_label}</strong>
                  </td>
                  <td>{b.room_label}</td>
                  <td>{b.unit_name}</td>
                  <td>{b.grade}</td>
                  <td>
                    <span className="row wrap">
                      {ATTRS.filter((a) => b.attributes[a]).map((a) => (
                        <span className="chip" key={a}>
                          {t(`roomAttr.${a}`)}
                        </span>
                      ))}
                    </span>
                  </td>
                  <td>{t(`bedState.${b.state}`)}</td>
                  <td>
                    {b.assignable ? (
                      <span className="badge info">{t('negotiation.available')}</span>
                    ) : (
                      <span className="badge block">
                        {b.blocking.length > 0
                          ? b.blocking
                              .map((code) =>
                                BLOCK_LABEL[code] ? t(BLOCK_LABEL[code]) : code,
                              )
                              .join(' · ')
                          : t('negotiation.unavailable')}
                      </span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}
