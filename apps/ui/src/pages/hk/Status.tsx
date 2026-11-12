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
import { ScopePicker, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';

const COLUMNS = [
  { key: 'dirty', tone: 'var(--bed-blocked)' },
  { key: 'in_progress', tone: 'var(--accent)' },
  { key: 'awaiting_inspection', tone: 'var(--bed-reserved)' },
  { key: 'released', tone: 'var(--bed-free)' },
] as const;

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function HkStatusPage({ boot }: Props) {
  const { t } = useTranslation();
  const [rows, setRows] = useState<HkUnitBoard[]>([]);
  const [scope, setScope] = useState('');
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

  // The périmètre cuts the board by place; every number below — the sort, the
  // footer, the strip — reads the cut list, so the board never shows a total
  // for units the reader has filtered away.
  const visible = useMemo(
    () => rows.filter((r) => unitInScope(scope, r.unit_id, boot)),
    [rows, scope, boot],
  );

  const sorted = useMemo(
    () =>
      [...visible].sort(
        (a, b) =>
          b.dirty + b.in_progress + b.awaiting_inspection -
            (a.dirty + a.in_progress + a.awaiting_inspection) || a.name.localeCompare(b.name),
      ),
    [visible],
  );

  const totals = useMemo(() => {
    const acc: Record<string, number> = {
      dirty: 0,
      in_progress: 0,
      awaiting_inspection: 0,
      released: 0,
    };
    for (const r of visible) for (const c of COLUMNS) acc[c.key] += r[c.key];
    return acc;
  }, [visible]);

  return (
    <>
      <div className="page-head">
        <h1>{t('hk.status.title')}</h1>
        <div className="controls">
          <Link to="/wall/hygiene">{t('hk.status.openWall')}</Link>
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="turnovers" units={exportUnits(scope, boot)} />}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="hks-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip
        stats={[
          { value: totals.dirty, label: t('hk.board.dirty') },
          { value: totals.in_progress, label: t('hk.board.in_progress') },
          {
            value: totals.awaiting_inspection,
            label: t('hk.board.awaiting_inspection'),
            tone: totals.awaiting_inspection > 0 ? 'warn' : 'default',
          },
          { value: totals.released, label: t('hk.board.released') },
        ]}
      />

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
