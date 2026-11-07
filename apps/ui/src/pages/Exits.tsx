/**
 * Discharges.
 *
 * Kept deliberately plain: at the end of a shift someone works down a list and
 * clicks one button per patient. The cleaning hold is applied automatically so
 * a bed never shows as free before housekeeping has had its time.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import type { Bootstrap, StayView } from '../types';
import { useBedIndex } from '../hooks/useBedIndex';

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

  return (
    <>
      <div className="page-head">
        <h1>{t('exits.title')}</h1>
        <div className="controls">
          <label style={{ marginBottom: 0 }}>{t('admin.blocks.ends')}</label>
          <input
            type="number"
            min={0}
            step={15}
            value={cleaningMinutes}
            style={{ width: 90 }}
            onChange={(e) => setCleaningMinutes(Number(e.target.value))}
          />
          <button onClick={() => void load()}>{t('common.retry')}</button>
        </div>
      </div>

      {error && <p className="error-text">{error}</p>}

      <div className="card">
        <h2>{t('exits.pending')}</h2>
        {stays.length === 0 ? (
          <div className="empty">{t('exits.noPending')}</div>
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
              {stays.map((s) => (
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
