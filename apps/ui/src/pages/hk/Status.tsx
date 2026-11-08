/**
 * Housekeeping status — the desk version of the wall board.
 *
 * Same numbers, framed for someone sitting down rather than someone standing in
 * a corridor: a table they can read across, with the units that owe work sorted
 * to the top. The wall gets the big-type rotating treatment; this gets the
 * detail, including the last time each unit moved.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import type { Bootstrap, HkUnitBoard } from '../../types';
import { FilterBar } from '../../components/FilterBar';

const COLUMNS = [
  { key: 'dirty', tone: 'var(--bed-blocked)' },
  { key: 'in_progress', tone: 'var(--accent)' },
  { key: 'cleaned', tone: 'var(--bed-cleaning)' },
  { key: 'awaiting_inspection', tone: 'var(--bed-reserved)' },
] as const;

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function HkStatusPage({ boot }: Props) {
  const { t } = useTranslation();
  const [rows, setRows] = useState<HkUnitBoard[]>([]);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setRows(await api.hygiene.board());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'hygiene', () => void load(), ['bed.']), () => void load());

  const sorted = useMemo(
    () =>
      [...rows].sort(
        (a, b) =>
          b.dirty + b.in_progress + b.awaiting_inspection -
            (a.dirty + a.in_progress + a.awaiting_inspection) || a.name.localeCompare(b.name),
      ),
    [rows],
  );

  const totals = useMemo(() => {
    const acc: Record<string, number> = {
      dirty: 0,
      in_progress: 0,
      cleaned: 0,
      awaiting_inspection: 0,
    };
    for (const r of rows) for (const c of COLUMNS) acc[c.key] += r[c.key];
    return acc;
  }, [rows]);

  return (
    <>
      <div className="page-head">
        <h1>{t('hk.status.title')}</h1>
        <div className="controls">
          <Link to="/wall/hygiene">{t('hk.status.openWall')}</Link>
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} />

      {error && <p className="error-text">{error}</p>}

      <div className="card">
        <h2>{t('hk.status.byUnit')}</h2>
        {sorted.length === 0 ? (
          <div className="empty">{t('hk.status.empty')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('hk.status.unit')}</th>
                {COLUMNS.map((c) => (
                  <th key={c.key}>{t(`hk.board.${c.key}`)}</th>
                ))}
                <th>{t('hk.status.outstanding')}</th>
              </tr>
            </thead>
            <tbody>
              {sorted.map((u) => {
                const owed = u.dirty + u.in_progress + u.awaiting_inspection;
                return (
                  <tr key={u.unit_id}>
                    <td>{u.name}</td>
                    {COLUMNS.map((c) => (
                      <td key={c.key}>
                        <span
                          className={u[c.key] > 0 ? undefined : 'muted'}
                          style={u[c.key] > 0 ? { color: c.tone, fontWeight: 700 } : undefined}
                        >
                          {u[c.key]}
                        </span>
                      </td>
                    ))}
                    <td className={owed > 0 ? undefined : 'muted'}>{owed}</td>
                  </tr>
                );
              })}
            </tbody>
            <tfoot>
              <tr>
                <th>{t('hk.status.total')}</th>
                {COLUMNS.map((c) => (
                  <th key={c.key}>{totals[c.key]}</th>
                ))}
                <th>
                  {totals.dirty + totals.in_progress + totals.awaiting_inspection}
                </th>
              </tr>
            </tfoot>
          </table>
        )}
      </div>
    </>
  );
}
