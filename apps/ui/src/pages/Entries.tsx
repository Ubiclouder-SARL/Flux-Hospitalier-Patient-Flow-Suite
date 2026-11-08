/**
 * Admitting a patient.
 *
 * The order of operations here is the safety model made visible: nothing is
 * written until the backend has evaluated the placement and the user has
 * acknowledged every non-informational check. "Evaluate first, then commit"
 * is also why the Confirm button can be trusted — it cannot be reached with an
 * unreviewed conflict still on the table.
 *
 * Two everyday dead ends are closed here rather than sent to another screen: a
 * patient with no dossier is created in place, and an admission that already
 * happened is declared as one. The declaration changes what the record *means*,
 * never what the rules enforce — a backdated admission can still be put in a
 * bed that was occupied at that hour, so the evaluate/acknowledge pass still
 * runs over it in full.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import type { AvailableBed, Bootstrap, Evaluation, MobilityLevel, PatientView } from '../types';
import { CheckDialog } from '../components/CheckDialog';
import { FilterBar } from '../components/FilterBar';
import { MobilityBadge, MobilitySelect } from '../components/MobilitySelect';
import { ScopePicker, scopeUnitIds } from '../components/ScopePicker';
import { SummaryStrip } from '../components/SummaryStrip';
import { inputToIso, zonedInputValue } from '../hospitalTime';

interface Props {
  boot: Bootstrap;
  user: CurrentUserLike;
}

type CurrentUserLike = { role: string };

/**
 * The blank new-dossier form.
 *
 * One object rather than eight fields, so the reset after a successful create
 * is a single line and cannot leave a stale value behind in one of them.
 */
const EMPTY_DRAFT: {
  external_ref: string;
  first_name: string;
  last_name: string;
  /**
   * Deliberately empty rather than defaulted. Sex decides which rooms this
   * person can go into, so guessing it — even "other" — is worse than asking.
   */
  sex: PatientView['sex'] | '';
  birth_date: string;
  phone: string;
  specialty_id: string;
  mobility_level: MobilityLevel;
} = {
  external_ref: '',
  first_name: '',
  last_name: '',
  sex: '',
  birth_date: '',
  phone: '',
  specialty_id: '',
  mobility_level: 'autonomous',
};

export function EntriesPage({ boot }: Props) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const [patients, setPatients] = useState<PatientView[]>([]);
  const [patient, setPatient] = useState<PatientView | null>(null);
  const [beds, setBeds] = useState<AvailableBed[]>([]);
  const [bed, setBed] = useState<AvailableBed | null>(null);
  // The admission time the operator is looking at is hospital wall-clock, not
  // the browser's and not UTC. Seeding from `toISOString()` wrote UTC into a
  // field read back as local, so a backdated admission west of Greenwich
  // landed in the future.
  const tz = boot.hospital?.timezone;
  const [start, setStart] = useState(() => zonedInputValue(tz));
  const [end, setEnd] = useState('');
  const [companionRelation, setCompanionRelation] = useState('');
  const [companionSex, setCompanionSex] = useState('');
  const [companionOvernight, setCompanionOvernight] = useState(false);
  const [evaluation, setEvaluation] = useState<Evaluation | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState<string | null>(null);
  const [scope, setScope] = useState('');
  // A search that finds nobody used to be the end of the shift's road. The
  // dossier is opened here and the admission carries straight on, because the
  // alternative is a second screen and a second trip back through this one.
  const [creating, setCreating] = useState(false);
  const [draft, setDraft] = useState(EMPTY_DRAFT);
  // "This already happened." A declaration of intent, not an override: it
  // records that the admission time is deliberately in the past. Conflicts are
  // neither suppressed nor pre-justified by it.
  const [pastEntry, setPastEntry] = useState(false);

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
          from: inputToIso(startRef.current, tz),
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

  // The fields the server will not accept without. Marking them here keeps the
  // submit button honest instead of letting a 400 arrive to explain it.
  const canCreate =
    !!draft.external_ref.trim() &&
    !!draft.first_name.trim() &&
    !!draft.last_name.trim() &&
    !!draft.sex &&
    !!draft.birth_date;

  // The declaration and the clock have to agree. A future time under an
  // "already happened" box is the one way this record can be wrong, so it is
  // shown rather than blocked — the ward may be minutes off and right anyway.
  const startIsFuture = pastEntry && new Date(inputToIso(start, tz)).getTime() > Date.now();

  async function createPatient() {
    if (!canCreate) return;
    setBusy(true);
    setError(null);
    try {
      const created = await api.createPatient({
        external_ref: draft.external_ref.trim(),
        first_name: draft.first_name.trim(),
        last_name: draft.last_name.trim(),
        sex: draft.sex,
        birth_date: draft.birth_date,
        specialty_id: draft.specialty_id || null,
        mobility_level: draft.mobility_level,
        phone: draft.phone.trim() || null,
        notes: null,
      });
      setCreating(false);
      setDraft(EMPTY_DRAFT);
      setDone(t('entries.created'));
      // Straight into the admission. The new record is an ordinary patient
      // from here, so the offered beds are queried for it like anyone else's.
      setQuery('');
      setPatients([]);
      setPatient(created);
    } catch (e) {
      // A reference already taken is the likeliest failure, and the form has
      // to stay open to fix it rather than swallow what was typed.
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function evaluateAndConfirm() {
    if (!patient || !bed) return;
    setBusy(true);
    setError(null);
    try {
      const ev = await api.evaluate({
        patient_id: patient.id,
        bed_id: bed.bed_id,
        planned_start: inputToIso(start, tz),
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
        planned_start: inputToIso(start, tz),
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
      // The next admission is a fresh one. A leftover "already happened"
      // would quietly mislabel it.
      setPastEntry(false);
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

        {/* Nobody matches, and the search box is not the end of it. The offer is
            made only once the query is long enough to have been a real try. */}
        {!patient && !creating && query.trim().length >= 2 && patients.length === 0 && (
          <div style={{ marginTop: '0.75rem' }}>
            <p className="muted">{t('entries.noMatch')}</p>
            <button onClick={() => setCreating(true)}>{t('entries.createPatient')}</button>
          </div>
        )}
      </div>

      {/* Hidden rather than discarded when a patient is picked, so cancelling
          that admission brings the half-written dossier back. */}
      {creating && !patient && (
        <div className="card">
          <h2>{t('entries.newPatient')}</h2>
          <div className="grid-controls" style={{ marginTop: '0.5rem' }}>
            <div>
              <label htmlFor="np-ref">{t('entries.ref')}</label>
              <input
                id="np-ref"
                value={draft.external_ref}
                onChange={(e) => setDraft({ ...draft, external_ref: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="np-first">{t('entries.firstName')}</label>
              <input
                id="np-first"
                value={draft.first_name}
                onChange={(e) => setDraft({ ...draft, first_name: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="np-last">{t('entries.lastName')}</label>
              <input
                id="np-last"
                value={draft.last_name}
                onChange={(e) => setDraft({ ...draft, last_name: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="np-sex">{t('availability.sex')}</label>
              <select
                id="np-sex"
                value={draft.sex}
                onChange={(e) => setDraft({ ...draft, sex: e.target.value as PatientView['sex'] })}
              >
                <option value="" disabled>
                  {t('common.select')}
                </option>
                <option value="female">{t('sex.female')}</option>
                <option value="male">{t('sex.male')}</option>
                <option value="other">{t('sex.other')}</option>
              </select>
            </div>
            <div>
              <label htmlFor="np-birth">{t('entries.birthDate')}</label>
              <input
                id="np-birth"
                type="date"
                value={draft.birth_date}
                onChange={(e) => setDraft({ ...draft, birth_date: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="np-phone">
                {t('entries.phone')} <span className="muted">({t('common.optional')})</span>
              </label>
              <input
                id="np-phone"
                type="tel"
                value={draft.phone}
                onChange={(e) => setDraft({ ...draft, phone: e.target.value })}
              />
            </div>
            {boot.specialties.length > 0 && (
              <div>
                <label htmlFor="np-spec">
                  {t('availability.specialty')} <span className="muted">({t('common.optional')})</span>
                </label>
                <select
                  id="np-spec"
                  value={draft.specialty_id}
                  onChange={(e) => setDraft({ ...draft, specialty_id: e.target.value })}
                >
                  <option value="">{t('common.none')}</option>
                  {boot.specialties.map((s) => (
                    <option key={s.id} value={s.id}>
                      {s.code}
                    </option>
                  ))}
                </select>
              </div>
            )}
            <div>
              <label htmlFor="np-mob">{t('mobility.label')}</label>
              <MobilitySelect
                id="np-mob"
                value={draft.mobility_level}
                onChange={(level) => setDraft({ ...draft, mobility_level: level })}
                disabled={busy}
              />
              <span className="muted">{t('mobility.hint')}</span>
            </div>
          </div>

          <div className="row" style={{ marginTop: '1rem', justifyContent: 'flex-end' }}>
            <button
              onClick={() => {
                setCreating(false);
                setDraft(EMPTY_DRAFT);
              }}
            >
              {t('common.back')}
            </button>
            <button className="primary" disabled={!canCreate || busy} onClick={() => void createPatient()}>
              {t('entries.createPatient')}
            </button>
          </div>
        </div>
      )}

      {patient && (
        <div className="card">
          <div className="row" style={{ marginBottom: '0.75rem' }}>
            <strong>
              {patient.first_name} {patient.last_name}
            </strong>
            <span className="muted">{patient.external_ref}</span>
            {/* What the ward, the porter and the driver have to be ready for.
                Read off the dossier, never retyped for this admission. */}
            <MobilityBadge level={patient.mobility_level} />
          </div>
          <div className="grid-controls">
            <div>
              <label>{t('availability.band')}</label>
              <div>{bandOf}</div>
            </div>
            <div>
              <label>
                {t('entries.arriving')}
                {pastEntry && <span className="muted"> · {t('entries.pastEntry')}</span>}
              </label>
              <input
                type="datetime-local"
                value={start}
                onChange={(e) => setStart(e.target.value)}
                style={startIsFuture ? { borderColor: 'var(--severity-warn)' } : undefined}
              />
            </div>
            <div>
              <label>
                {t('bed.leaving')} <span className="muted">({t('common.optional')})</span>
              </label>
              <input type="datetime-local" value={end} onChange={(e) => setEnd(e.target.value)} />
            </div>
          </div>

          <label className="checkbox" style={{ marginTop: '0.75rem' }}>
            <input
              type="checkbox"
              checked={pastEntry}
              onChange={(e) => setPastEntry(e.target.checked)}
            />
            {t('entries.pastEntry')}
          </label>
          {pastEntry && (
            <p
              className="muted"
              style={startIsFuture ? { color: 'var(--severity-warn)' } : undefined}
            >
              {t('entries.pastEntryHint')}
            </p>
          )}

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
                setPastEntry(false);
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
