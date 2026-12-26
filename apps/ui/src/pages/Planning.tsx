/**
 * Bed-by-day grid. The "future usage" question answered in one screen.
 *
 * The first column is pinned so the bed label stays readable while the horizon
 * scrolls sideways — on a 129-bed board at a week ahead, horizontal scrolling
 * without a pinned label is unusable.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import type { Bootstrap, PlanningResponse } from '../types';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function PlanningPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const [days, setDays] = useState(7);
  const [unitId, setUnitId] = useState('');
  const [data, setData] = useState<PlanningResponse | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const from = new Date();
      from.setHours(0, 0, 0, 0);
      setData(await api.planning(from.toISOString(), days));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [days]);

  useEffect(() => {
    void load();
  }, [load]);

  // Admissions, moves and discharges all change the future grid; redraw it live.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  const rows = (data?.rows ?? []).filter((r) => unitInScope(unitId, r.unit_id, boot));

  return (
    <>
      <div className="page-head">
        <h1>{t('planning.title')}</h1>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="stays" units={exportUnits(unitId, boot)} />}
      >
        <ScopePicker boot={boot} value={unitId} onChange={setUnitId} id="pln-scope" />
        <div className="filter-group">
          <label htmlFor="pln-horizon">{t('planning.horizon')}</label>
          <select id="pln-horizon" value={days} onChange={(e) => setDays(Number(e.target.value))}>
            {[3, 7, 14, 30].map((d) => (
              <option key={d} value={d}>
                {d} {t('common.days')}
              </option>
            ))}
          </select>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {!data && !error && <p>{t('common.loading')}</p>}

      {data && (
        <div className="gantt-wrap">
          <table className="gantt">
            <thead>
              <tr>
                <th className="sticky">{t('common.bed')}</th>
                {data.rows[0]?.cells.map((c) => (
                  <th key={c.day} style={{ textAlign: 'center' }}>
                    {new Date(c.day).toLocaleDateString(i18n.language, {
                      weekday: 'short',
                      day: '2-digit',
                    })}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.bed_id}>
                  <td className="sticky">
                    <strong>{r.bed_label}</strong>{' '}
                    <span className="muted">
                      {/* The bed label is the room code in every current
                          ward; repeating it reads as a defect. Only the
                          parts that add information are written. */}
                      {r.room_label === r.bed_label ? '' : `${r.room_label} · `}
                      {r.unit_name} · G{r.grade}
                    </span>
                  </td>
                  {r.cells.map((c) => (
                    <td key={c.day} className={`cell ${c.state}`} title={c.patient ?? t(`bed.${c.state}`)}>
                      <span>{c.patient ?? ''}</span>
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
