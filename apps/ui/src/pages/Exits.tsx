/**
 * Discharges.
 *
 * Kept deliberately plain: at the end of a shift someone works down a list and
 * clicks one button per patient. The cleaning hold is applied automatically so
 * a bed never shows as free before housekeeping has had its time.
 *
 * The recorded moment is not always the moment of typing. A ward that cleared a
 * bed at six and reaches the terminal at nine owes the record the six o'clock,
 * or every occupancy figure for that morning is wrong — so the actual time is
 * captured here and the server anchors the stay, the movement and the cleaning
 * block to the same instant.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import type { Bootstrap, StayView } from '../types';
import { useBedIndex } from '../hooks/useBedIndex';
import { foldQuery } from '../components/StayPicker';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';
import { SummaryStrip } from '../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/**
 * A `datetime-local` value is wall-clock time, not the UTC that `toISOString`
 * writes. Handing it the UTC string would show the field an offset away from
 * the clock on the wall, and west of Greenwich that default lands in the
 * future — which is the one thing a backdated discharge cannot be.
 */
function localInputValue(d: Date): string {
  const pad = (n: number) => String(n).padStart(2, '0');
  return (
    `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}` +
    `T${pad(d.getHours())}:${pad(d.getMinutes())}`
  );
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
  // Backdating is opt-in and explicit. Off, the server stamps `now()` and this
  // page behaves exactly as it always did; on, every discharge below carries
  // the time that was written here.
  const [recordPast, setRecordPast] = useState(false);
  const [recordAt, setRecordAt] = useState(() => localInputValue(new Date()));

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
      // `at` is omitted entirely rather than sent as null when the control is
      // off: the server reads an absent field as "now" and a null as a value
      // it has to make sense of.
      const body: Record<string, unknown> = { cleaning_minutes: cleaningMinutes };
      if (recordPast) body.at = new Date(recordAt).toISOString();
      await api.discharge(s.id, body);
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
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

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="stays" units={exportUnits(scope, boot)} />}
      >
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
          <label htmlFor="exit-clean">{t('common.ends')}</label>
          <input
            id="exit-clean"
            type="number"
            min={0}
            step={15}
            value={cleaningMinutes}
            onChange={(e) => setCleaningMinutes(Number(e.target.value))}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="exit-past">{t('exits.recordPast')}</label>
          <span className="filter-check">
            <input
              id="exit-past"
              type="checkbox"
              checked={recordPast}
              onChange={(e) => {
                setRecordPast(e.target.checked);
                // Opening the field re-arms it with the current time, so the
                // default is always the honest one, not whenever this page
                // happened to mount.
                if (e.target.checked) setRecordAt(localInputValue(new Date()));
              }}
            />
          </span>
        </div>
      </FilterBar>

      {recordPast && (
        <div className="card">
          <div className="grid-controls">
            <div>
              <label htmlFor="exit-record-at">{t('exits.recordAt')}</label>
              <input
                id="exit-record-at"
                type="datetime-local"
                value={recordAt}
                onChange={(e) => setRecordAt(e.target.value)}
              />
            </div>
          </div>
          <p className="muted" style={{ marginTop: '0.6rem' }}>
            {t('exits.recordPastHint')}
          </p>
        </div>
      )}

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
                <th>{t('common.bed')}</th>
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
