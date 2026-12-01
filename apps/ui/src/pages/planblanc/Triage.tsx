/**
 * Triage — the relevé, typed in the app.
 *
 * This is where a victim enters the surge. The nurse at the crisis post picks
 * the crisis unit they are standing at, the PB bracelet code of the person in
 * front of them, and the severity. The screen shows, right next to the crisis
 * unit, where the destination rule says that victim goes — so the map is
 * visible before the decision, not a surprise after.
 *
 * The override control is the human's escape hatch from the map. Choosing a
 * different destination is never blocked: care comes first, so the victim is
 * placed and the deviation is flagged for the Supervision cell instead of
 * stopping the admission. That is the whole philosophy of the chain, and the
 * UI has to make it obvious that overriding is allowed but watched.
 *
 * Anyone in the module can triage. The gate is on the approvals, not here.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import { ActivationPicker, usePbActivations } from './shared';
import type {
  Bootstrap,
  CurrentUser,
  ModuleView,
  PbTriageRecord,
  PbVictimDirectory,
} from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

const SEVERITIES = ['critical', 'urgent', 'standard', 'minor'] as const;

export function PbTriagePage({ boot }: Props) {
  const { t } = useTranslation();
  const picker = usePbActivations();
  const [directory, setDirectory] = useState<PbVictimDirectory | null>(null);
  const [records, setRecords] = useState<PbTriageRecord[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [crisisUnit, setCrisisUnit] = useState('');
  const [patient, setPatient] = useState('');
  const [severity, setSeverity] = useState<string>('urgent');
  const [override, setOverride] = useState('');
  const [note, setNote] = useState('');

  const load = useCallback(async () => {
    try {
      const dir = await api.planblanc.victimDirectory();
      setDirectory(dir);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!picker.activeId) {
      setRecords([]);
      return;
    }
    (async () => {
      try {
        setRecords(await api.planblanc.triage(picker.activeId));
        setError(null);
      } catch (e) {
        setError(String(e));
      }
    })();
  }, [picker.activeId]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['planblanc.']), () => void load());

  const selectedRule = useMemo(
    () => directory?.crisis_units.find((u) => u.unit_id === crisisUnit) ?? null,
    [directory, crisisUnit],
  );

  const isOverride = override !== '' && override !== selectedRule?.target_unit_id;

  async function submit() {
    if (!picker.activeId || !crisisUnit || !patient) return;
    setBusy(true);
    try {
      const res = await api.planblanc.postTriage(picker.activeId, {
        patient_id: patient,
        crisis_unit_id: crisisUnit,
        severity,
        note: note || null,
        override_unit_id: isOverride ? override : null,
      });
      setNotice(
        res.status === 'not_taken'
          ? t('pb.triage.notTakenNotice')
          : t('pb.triage.placedNotice', { unit: res.placed_unit_label ?? '' }),
      );
      setNote('');
      setOverride('');
      setPatient('');
      const [dir, recs] = await Promise.all([
        api.planblanc.victimDirectory(),
        api.planblanc.triage(picker.activeId),
      ]);
      setDirectory(dir);
      setRecords(recs);
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.triage.title')}</h1>
        <div className="controls">
          <ExportButton dataset="pb_triage" />
          <PrintButton
            doc={() => ({
              title: t('print.pb.triage.title'),
              subtitle: picker.activation
                ? `${picker.activation.trigger_reason}`
                : undefined,
              landscape: true,
              tables: [
                {
                  columns: [
                    t('pb.triage.patient'),
                    t('pb.triage.crisisUnit'),
                    t('pb.triage.severity'),
                    t('pb.triage.kind'),
                    t('pb.triage.target'),
                    t('pb.triage.approval'),
                    t('pb.triage.recordedAt'),
                  ],
                  rows: records.map((r) => [
                    r.patient_name,
                    r.crisis_unit,
                    t(`pb.severity.${r.severity}`),
                    r.admission_kind ? t(`pb.admissionKind.${r.admission_kind}`) : '—',
                    r.target_unit_label ?? '—',
                    t(`pb.approval.${r.approval_state}`),
                    printStamp(r.recorded_at),
                  ]),
                },
              ],
              signature: t('pb.trigger.signature'),
            })}
          />
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} busy={busy}>
        <ActivationPicker state={picker} />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {notice && <p className="ok-text">{notice}</p>}

      {!picker.activeId ? (
        <div className="card">
          <div className="empty">{t('pb.triage.noActivation')}</div>
        </div>
      ) : (
        <>
          <div className="card">
            <h2>{t('pb.triage.form')}</h2>
            <div className="filter-bar">
              <div className="filter-group">
                <label htmlFor="pb-tr-unit">{t('pb.triage.crisisUnit')}</label>
                <select
                  id="pb-tr-unit"
                  value={crisisUnit}
                  disabled={busy}
                  onChange={(e) => setCrisisUnit(e.target.value)}
                >
                  <option value="">—</option>
                  {(directory?.crisis_units ?? []).map((u) => (
                    <option key={u.unit_id} value={u.unit_id}>
                      {u.code} · {u.name}
                    </option>
                  ))}
                </select>
                {selectedRule && (
                  <p className="muted">
                    {t('pb.triage.ruleSays')}{' '}
                    <strong>{t(`pb.admissionKind.${selectedRule.admission_kind}`)}</strong>
                    {selectedRule.target_unit_name
                      ? ` → ${selectedRule.target_unit_code} (${selectedRule.target_unit_name})`
                      : ''}
                  </p>
                )}
              </div>

              <div className="filter-group">
                <label htmlFor="pb-tr-patient">{t('pb.triage.patient')}</label>
                <select
                  id="pb-tr-patient"
                  value={patient}
                  disabled={busy}
                  onChange={(e) => setPatient(e.target.value)}
                >
                  <option value="">—</option>
                  {(directory?.pb_pool ?? []).map((p) => (
                    <option key={p.patient_id} value={p.patient_id}>
                      {p.pb_code}
                    </option>
                  ))}
                </select>
              </div>

              <div className="filter-group">
                <label htmlFor="pb-tr-sev">{t('pb.triage.severity')}</label>
                <select
                  id="pb-tr-sev"
                  value={severity}
                  disabled={busy}
                  onChange={(e) => setSeverity(e.target.value)}
                >
                  {SEVERITIES.map((s) => (
                    <option key={s} value={s}>
                      {t(`pb.severity.${s}`)}
                    </option>
                  ))}
                </select>
              </div>

              <div className="filter-group">
                <label htmlFor="pb-tr-override">{t('pb.triage.override')}</label>
                <select
                  id="pb-tr-override"
                  value={override}
                  disabled={busy || !selectedRule}
                  onChange={(e) => setOverride(e.target.value)}
                >
                  <option value="">{t('pb.triage.overrideNone')}</option>
                  {boot.units.map((u) => (
                    <option key={u.id} value={u.id}>
                      {u.code} · {u.name}
                    </option>
                  ))}
                </select>
                {isOverride && (
                  <p className="pb-hint warn">{t('pb.triage.overrideWarn')}</p>
                )}
              </div>

              <div className="filter-group">
                <label htmlFor="pb-tr-note">{t('common.notes')}</label>
                <input
                  id="pb-tr-note"
                  type="text"
                  value={note}
                  disabled={busy}
                  onChange={(e) => setNote(e.target.value)}
                />
              </div>

              <button
                className="primary"
                disabled={busy || !crisisUnit || !patient}
                onClick={() => void submit()}
              >
                {t('pb.triage.submit')}
              </button>
            </div>
          </div>

          <div className="card">
            <h2>{t('pb.triage.list')}</h2>
            {records.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('pb.triage.patient')}</th>
                    <th>{t('pb.triage.crisisUnit')}</th>
                    <th>{t('pb.triage.severity')}</th>
                    <th>{t('pb.triage.kind')}</th>
                    <th>{t('pb.triage.target')}</th>
                    <th>{t('pb.triage.approval')}</th>
                    <th>{t('pb.triage.recordedAt')}</th>
                  </tr>
                </thead>
                <tbody>
                  {records.map((r) => (
                    <tr key={r.id} className={r.approval_state === 'pending' ? 'pb-pending' : undefined}>
                      <td>{r.patient_name}</td>
                      <td>{r.crisis_unit}</td>
                      <td>{t(`pb.severity.${r.severity}`)}</td>
                      <td>{r.admission_kind ? t(`pb.admissionKind.${r.admission_kind}`) : '—'}</td>
                      <td>{r.target_unit_label ?? '—'}</td>
                      <td>
                        <span className={`pb-badge pb-badge-${r.approval_state}`}>
                          {t(`pb.approval.${r.approval_state}`)}
                        </span>
                      </td>
                      <td>{printStamp(r.recorded_at)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </>
      )}
    </>
  );
}