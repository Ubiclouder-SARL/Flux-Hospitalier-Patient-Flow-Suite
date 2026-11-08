/**
 * Discharges.
 *
 * Kept deliberately plain: at the end of a shift someone works down a list and
 * clicks one button per patient. The cleaning hold is applied automatically so
 * a bed never shows as free before housekeeping has had its time.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import type { Bootstrap, StayView } from '../types';
import { useBedIndex } from '../hooks/useBedIndex';
import { foldQuery } from '../components/StayPicker';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, unitInScope } from '../components/ScopePicker';
import { SummaryStrip } from '../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function ExitsPage({ boot }: Props) {
  const { t } = useTranslation();
  const { label: bedLabel } = useBedIndex();
  const [stays, setStays] = useState<StayView[]>([]);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [cleaningMinutes, setCleaningMinutes] = useState(90);
  const [query, setQuery] = useState('');
  const [scope, setScope] = useState('');

  const load = useCallback(async () => {
    try {
      setStays(await api.stays('active'));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  // A discharge anywhere on the network frees a bed and changes the waiting
  // list, so keep this list live too.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  async function discharge(s: StayView) {
    if (!window.confirm(t('exits.confirmDischarge', { patient: s.patient_name }))) return;
    setBusyId(s.id);
    try {
      await api.discharge(s.id, { cleaning_minutes: cleaningMinutes });
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyId(null);
    }
  }

  const unitName = (id: string) => boot.units.find((u) => u.id === id)?.name ?? '—';

  // A ward with forty pending discharges is unreadable at the end of a shift,
  // and the person looking for one patient should not have to scan forty rows
  // to be sure they found them. Same folding as the picker, so "eugene" finds
  // "Eugène" here too.
  const visible = useMemo(() => {
    const inScope = stays.filter((s) => unitInScope(scope, s.unit_id, boot));
    const q = foldQuery(query.trim());
    if (!q) return inScope;
    const words = q.split(/\s+/);
    return inScope.filter((s) => {
      const hay = foldQuery(`${s.patient_name} ${bedLabel(s.bed_id)} ${unitName(s.unit_id)}`);
      return words.every((w) => hay.includes(w));
    });
  }, [stays, query, scope, boot, bedLabel]);

  return (
    <>
      <div className="page-head">
        <h1>{t('exits.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="exit-scope" />
        <div className="filter-group search-group">
          <label htmlFor="exit-q">{t('common.search')}</label>
          <input
            id="exit-q"
            type="search"
            value={query}
            placeholder={t('stayPicker.placeholder')}
            aria-label={t('stayPicker.searchAria')}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="exit-clean">{t('admin.blocks.ends')}</label>
          <input
            id="exit-clean"
            type="number"
            min={0}
            step={15}
            value={cleaningMinutes}
            onChange={(e) => setCleaningMinutes(Number(e.target.value))}
          />
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip stats={[{ value: visible.length, label: t('exits.shown') }]} />

      <div className="card">
        <h2>
          {t('exits.pending')}
          {query.trim() && (
            <span className="muted"> · {visible.length} / {stays.length}</span>
          )}
        </h2>
        {stays.length === 0 ? (
          <div className="empty">{t('exits.noPending')}</div>
        ) : visible.length === 0 ? (
          <div className="empty">{t('stayPicker.noResult')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('entries.pickPatient')}</th>
                <th>{t('admin.blocks.bed')}</th>
                <th>{t('common.of')}</th>
                <th>{t('bed.arriving')}</th>
                <th>{t('common.actions')}</th>
              </tr>
            </thead>
            <tbody>
              {visible.map((s) => (
                <tr key={s.id}>
                  <td>{s.patient_name}</td>
                  <td>{bedLabel(s.bed_id)}</td>
                  <td className="muted">{unitName(s.unit_id)}</td>
                  <td className="muted">{new Date(s.planned_start).toLocaleString()}</td>
                  <td>
                    <button
                      className="danger"
                      disabled={busyId === s.id}
                      onClick={() => void discharge(s)}
                    >
                      {busyId === s.id ? t('common.loading') : t('exits.discharge')}
                    </button>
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
