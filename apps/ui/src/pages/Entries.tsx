/**
 * Admitting a patient.
 *
 * The order of operations here is the safety model made visible: nothing is
 * written until the backend has evaluated the placement and the user has
 * acknowledged every non-informational check. "Evaluate first, then commit"
 * is also why the Confirm button can be trusted — it cannot be reached with an
 * unreviewed conflict still on the table.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import type { AvailableBed, Bootstrap, Evaluation, PatientView } from '../types';
import { CheckDialog } from '../components/CheckDialog';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, scopeUnitIds } from '../components/ScopePicker';
import { SummaryStrip } from '../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: CurrentUserLike;
}

type CurrentUserLike = { role: string };

export function EntriesPage({ boot }: Props) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const [patients, setPatients] = useState<PatientView[]>([]);
  const [patient, setPatient] = useState<PatientView | null>(null);
  const [beds, setBeds] = useState<AvailableBed[]>([]);
  const [bed, setBed] = useState<AvailableBed | null>(null);
  const [start, setStart] = useState(() => new Date().toISOString().slice(0, 16));
  const [end, setEnd] = useState('');
  const [companionRelation, setCompanionRelation] = useState('');
  const [companionSex, setCompanionSex] = useState('');
  const [companionOvernight, setCompanionOvernight] = useState(false);
  const [evaluation, setEvaluation] = useState<Evaluation | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [scope, setScope] = useState('');

  // The offered beds are re-queried whenever the périmètre changes, so the
  // list always reflects where the user is looking. `start` is read through a
  // ref rather than a dependency: the arrival time is captured at query time,
  // but nudging it should not fire a fresh availability call the way a scope
  // change does.
  const startRef = useRef(start);
  startRef.current = start;

  async function search(q: string) {
    setQuery(q);
    setPatient(null);
    if (q.trim().length < 2) {
      setPatients([]);
      return;
    }
    try {
      setPatients(await api.patients(q));
    } catch (e) {
      setError(String(e));
    }
  }

  const loadBeds = useCallback(
    async (p: PatientView) => {
      setBed(null);
      setEvaluation(null);
      try {
        const res = await api.availability({
          from: new Date(startRef.current).toISOString(),
          sex: p.sex,
          band: p.band_code ?? undefined,
          specialty_id: p.specialty_id ?? undefined,
          units: scope ? scopeUnitIds(scope, boot).join(',') : undefined,
        });
        setBeds(res.results);
      } catch (e) {
        setError(String(e));
      }
    },
    [scope, boot],
  );

  // Picking a patient and moving the périmètre both drive the same query, so
  // the offered beds follow the scope without the user re-picking anyone.
  useEffect(() => {
    if (!patient) return;
    void loadBeds(patient);
  }, [patient, loadBeds]);

  const bandOf = useMemo(() => {
    const b = boot.bands.find((x) => x.code === patient?.band_code);
    return b ? `${b.code} (${b.min_age}–${b.max_age ?? '∞'})` : patient?.band_code ?? '—';
  }, [boot.bands, patient]);

  // How many wards the offered beds are spread over — read off the rows the
  // list actually shows, so the strip never quotes a number the user cannot
  // see under it.
  const offeredUnits = useMemo(() => new Set(beds.map((b) => b.unit_id)).size, [beds]);

  async function evaluateAndConfirm() {
    if (!patient || !bed) return;
    setBusy(true);
    setError(null);
    try {
      const ev = await api.evaluate({
        patient_id: patient.id,
        bed_id: bed.bed_id,
        planned_start: new Date(start).toISOString(),
        planned_end: end ? new Date(end).toISOString() : null,
      });
      setEvaluation(ev);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function commit(acknowledged: string[]) {
    if (!patient || !bed) return;
    setBusy(true);
    try {
      await api.admit({
        patient_id: patient.id,
        bed_id: bed.bed_id,
        planned_start: new Date(start).toISOString(),
        planned_end: end ? new Date(end).toISOString() : null,
        acknowledge: acknowledged,
        reason: null,
        companion_relation: companionRelation || null,
        companion_sex: companionSex || null,
        companion_overnight: companionOvernight,
      });
      setDone(t('entries.admitted'));
      setEvaluation(null);
      setPatient(null);
      setBed(null);
      setBeds([]);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
      setEvaluation(null);
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('entries.title')}</h1>
      </div>

      <FilterBar
        onRefresh={() => {
          if (patient) void loadBeds(patient);
        }}
        busy={busy}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="ent-scope" />
      </FilterBar>

      {done && <p className="ok-text">{done}</p>}
      {error && <p className="error-text">{error}</p>}

      <div className="card">
        <label htmlFor="pq">{t('entries.pickPatient')}</label>
        <input
          id="pq"
          value={patient ? `${patient.first_name} ${patient.last_name} (${patient.external_ref})` : query}
          placeholder={t('entries.searchPatientPlaceholder')}
          onChange={(e) => void search(e.target.value)}
          disabled={!!patient}
        />

        {!patient && patients.length > 0 && (
          <table style={{ marginTop: '0.5rem' }}>
            <tbody>
              {patients.slice(0, 8).map((p) => (
                <tr key={p.id} style={{ cursor: 'pointer' }} onClick={() => setPatient(p)}>
                  <td>
                    {p.first_name} {p.last_name}
                  </td>
                  <td className="muted">{p.external_ref}</td>
                  <td className="muted">{p.band_code}</td>
                  <td className="muted">{t(`sex.${p.sex}`)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {patient && (
        <div className="card">
          <div className="grid-controls">
            <div>
              <label>{t('availability.band')}</label>
              <div>{bandOf}</div>
            </div>
            <div>
              <label>{t('entries.arriving')}</label>
              <input type="datetime-local" value={start} onChange={(e) => setStart(e.target.value)} />
            </div>
            <div>
              <label>
                {t('bed.leaving')} <span className="muted">({t('common.optional')})</span>
              </label>
              <input type="datetime-local" value={end} onChange={(e) => setEnd(e.target.value)} />
            </div>
          </div>

          <div className="companion-fields" style={{ marginTop: '1rem' }}>
            <label>{t('entries.companion')}</label>
            <div className="grid-controls">
              <div>
                <label>{t('entries.companionRelation')}</label>
                <select
                  value={companionRelation}
                  onChange={(e) => {
                    setCompanionRelation(e.target.value);
                    if (!e.target.value) {
                      setCompanionSex('');
                      setCompanionOvernight(false);
                    }
                  }}
                >
                  <option value="">{t('entries.noCompanion')}</option>
                  {['parent', 'mother', 'father', 'spouse', 'child', 'other'].map((r) => (
                    <option key={r} value={r}>
                      {t(`companion.${r}`)}
                    </option>
                  ))}
                </select>
              </div>
              {companionRelation && (
                <div>
                  <label>{t('entries.companionSex')}</label>
                  <select value={companionSex} onChange={(e) => setCompanionSex(e.target.value)}>
                    <option value="">{t('common.unknown', { defaultValue: 'Unknown' })}</option>
                    <option value="female">{t('sex.female')}</option>
                    <option value="male">{t('sex.male')}</option>
                    <option value="other">{t('sex.other')}</option>
                  </select>
                </div>
              )}
              {companionRelation && (
                <label className="checkbox">
                  <input
                    type="checkbox"
                    checked={companionOvernight}
                    onChange={(e) => setCompanionOvernight(e.target.checked)}
                  />
                  {t('entries.companionOvernight')}
                </label>
              )}
            </div>
          </div>

          <h3 style={{ marginTop: '1rem' }}>{t('entries.suggestedBeds')}</h3>
          {beds.length > 0 && (
            <SummaryStrip
              stats={[
                { value: beds.length, label: t('entries.bedsOffered') },
                { value: offeredUnits, label: t('entries.unitsOffered') },
              ]}
            />
          )}
          {beds.length === 0 ? (
            <div className="empty">{t('entries.noBedSuggested')}</div>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>{t('admin.blocks.bed')}</th>
                  <th>{t('common.of')}</th>
                  <th>{t('common.grade')}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {beds.map((b) => (
                  <tr key={b.bed_id}>
                    <td>
                      <label style={{ marginBottom: 0, cursor: 'pointer' }}>
                        <input
                          type="radio"
                          name="bed"
                          style={{ width: 'auto', marginRight: '0.4rem' }}
                          checked={bed?.bed_id === b.bed_id}
                          onChange={() => setBed(b)}
                        />
                        {b.bed_label}
                      </label>
                    </td>
                    <td className="muted">
                      {b.room_label} · {b.unit_name}
                    </td>
                    <td>{b.grade}</td>
                    <td>
                      {b.frees_at && (
                        <span className="muted">
                          {t('availability.freesAt')}{' '}
                          {new Date(b.frees_at).toLocaleDateString()}
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}

          <div className="row" style={{ marginTop: '1rem', justifyContent: 'flex-end' }}>
            <button
              onClick={() => {
                setPatient(null);
                setBed(null);
              }}
            >
              {t('common.cancel')}
            </button>
            <button className="primary" disabled={!bed || busy} onClick={() => void evaluateAndConfirm()}>
              {t('entries.admit')}
            </button>
          </div>
        </div>
      )}

      {evaluation && (
        <CheckDialog
          evaluation={evaluation}
          title={t('check.title')}
          confirmLabel={t('entries.admit')}
          busy={busy}
          onConfirm={(acks) => void commit(acks)}
          onCancel={() => setEvaluation(null)}
        />
      )}
    </>
  );
}
