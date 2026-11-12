/**
 * Visiting hours.
 *
 * A week grid per unit, and the important cell is the empty one. A unit with
 * no hours configured for a day is **closed** on that day, not open — the
 * permissive reading of silence is the answer that gets someone hurt, so the
 * grid says "closed" rather than leaving a blank the reader fills in with
 * whatever they assumed.
 *
 * The editor writes one cell at a time. Bulk-copying a week is how a holiday
 * ends up looking like a Tuesday.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { hospitalClock } from '../../hospitalTime';
import type { Bootstrap, VisitingHours } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function VisitHoursPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const [hours, setHours] = useState<VisitingHours[]>([]);
  const [unitId, setUnitId] = useState('');
  const [day, setDay] = useState(() => hospitalClock(tz).weekdayMonday0);
  const [starts, setStarts] = useState('14:00');
  const [ends, setEnds] = useState('18:00');
  const [maxVisitors, setMaxVisitors] = useState('4');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setHours(await api.visites.hours());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'visites', () => void load()), () => void load());

  const units = useMemo(
    () => [...boot.units].sort((a, b) => a.name.localeCompare(b.name)),
    [boot.units],
  );

  const selectedUnit = unitId || units[0]?.id || '';

  const forUnit = useMemo(
    () => hours.filter((h) => h.unit_id === selectedUnit),
    [hours, selectedUnit],
  );

  /** Indexed by weekday so a missing day is distinguishable from a blank one. */
  const byDay = useMemo(() => {
    const m = new Map<number, VisitingHours>();
    for (const h of forUnit) m.set(h.day_of_week, h);
    return m;
  }, [forUnit]);

  const configured = byDay.size;

  async function save() {
    if (!selectedUnit) return;
    setBusy(true);
    try {
      await api.visites.setHours({
        unit_id: selectedUnit,
        day_of_week: Number(day),
        starts,
        ends,
        max_visitors: Number(maxVisitors) || 4,
      });
      setNote(
        t('visit.hours.saved', {
          unit: units.find((u) => u.id === selectedUnit)?.name ?? '',
          day: t(`visit.day.${day}`),
          starts,
          ends,
        }),
      );
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove(dow: number) {
    const existing = byDay.get(dow);
    if (!existing) return;
    setBusy(true);
    try {
      await api.visites.deleteHours(existing.id);
      setNote(
        t('visit.hours.cleared', {
          unit: units.find((u) => u.id === selectedUnit)?.name ?? '',
          day: t(`visit.day.${dow}`),
        }),
      );
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('visit.hours.title')}</h1>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="visit_hours" />}
      />

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <div className="card hours-form">
        <h2>{t('visit.hours.editHours')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="hu-unit">{t('visit.hours.unit')}</label>
            <select id="hu-unit" value={selectedUnit} onChange={(e) => setUnitId(e.target.value)}>
              {units.map((u) => (
                <option key={u.id} value={u.id}>
                  {u.name}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="hu-day">{t('visit.hours.day')}</label>
            <select id="hu-day" value={day} onChange={(e) => setDay(Number(e.target.value))}>
              {[0, 1, 2, 3, 4, 5, 6].map((d) => (
                <option key={d} value={d}>
                  {t(`visit.day.${d}`)}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="hu-start">{t('visit.hours.from')}</label>
            <input id="hu-start" type="time" value={starts} onChange={(e) => setStarts(e.target.value)} />
          </div>
          <div className="filter-group">
            <label htmlFor="hu-end">{t('visit.hours.to')}</label>
            <input id="hu-end" type="time" value={ends} onChange={(e) => setEnds(e.target.value)} />
          </div>
          <div className="filter-group">
            <label htmlFor="hu-max">{t('visit.hours.maxVisitors')}</label>
            <input
              id="hu-max"
              type="number"
              min="1"
              value={maxVisitors}
              onChange={(e) => setMaxVisitors(e.target.value)}
            />
          </div>
          <div className="filter-group fleet-add">
            <button className="primary" disabled={busy || !selectedUnit} onClick={() => void save()}>
              {t('visit.hours.save')}
            </button>
          </div>
        </div>
      </div>

      <div className="card">
        <div className="hours-summary">
          <h2>{units.find((u) => u.id === selectedUnit)?.name ?? ''}</h2>
          <span className="muted">
            {t('visit.hours.daysConfigured', { count: configured })}
            {configured < 7 && ` · ${t('visit.hours.restClosed')}`}
          </span>
        </div>
        <div className="week-grid">
          {[0, 1, 2, 3, 4, 5, 6].map((d) => {
            const h = byDay.get(d);
            return (
              <div key={d} className={`week-cell${h ? ' configured' : ' closed'}`}>
                <div className="week-day">{t(`visit.day.${d}`)}</div>
                {h ? (
                  <>
                    <div className="week-hours">
                      {h.starts} – {h.ends}
                    </div>
                    <div className="week-max">
                      {t('visit.hours.maxLabel', { count: h.max_visitors })}
                    </div>
                    <button
                      className="ghost week-clear"
                      disabled={busy}
                      onClick={() => void remove(d)}
                    >
                      {t('visit.hours.clear')}
                    </button>
                  </>
                ) : (
                  <div className="week-closed-label">{t('visit.closed')}</div>
                )}
              </div>
            );
          })}
        </div>
      </div>
    </>
  );
}
