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
 *
 * The bed itself can be reached two ways. The suggestion engine ranks what it
 * thinks fits, and that stays the default because it is right more often than
 * not. But a ranking is advice, and a ward sometimes knows better: the frame
 * under the window, the bed two doors down from the spouse already admitted.
 * Manual mode lets the operator point at any bed in the périmètre. It bypasses
 * nothing — `admit` runs the same rule matrix over a hand-picked bed as over a
 * suggested one, with the `no_double_booking` constraint behind that. Manual
 * means unadvised, not unverified.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import type {
  AvailableBed,
  BedState,
  Bootstrap,
  Evaluation,
  MobilityLevel,
  PatientView,
  UnitBoard,
} from '../types';
import { CheckDialog } from '../components/CheckDialog';
import { FilterBar } from '../components/FilterBar';
import { MobilityBadge, MobilitySelect } from '../components/MobilitySelect';
import { ScopePicker, scopeUnitIds } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';
import { SummaryStrip } from '../components/SummaryStrip';
import { inputToIso, zonedInputValue } from '../hospitalTime';
import { atLeast } from '../roles';

interface Props {
  boot: Bootstrap;
  user: CurrentUserLike;
}

type CurrentUserLike = { role: string };

/**
 * A bed the operator has pointed at, from either source.
 *
 * The suggestion engine and the ward board describe the same frame in two
 * different shapes. The admission only ever needs the id, so both are folded
 * into this small type rather than carried as a union: a hand-picked bed then
 * travels the exact same evaluate/commit path as a suggested one, instead of a
 * parallel one that can drift away from it.
 */
interface BedChoice {
  bed_id: string;
  label: string;
  /** Where it is, for the line the operator confirms against: room · unit. */
  where: string;
  /** Known in manual mode. The engine only ever offers free beds. */
  state?: BedState;
  /** Whoever is in it right now, so a hand-pick is made with eyes open. */
  occupant?: string | null;
}

function fromAvailableBed(b: AvailableBed): BedChoice {
  return {
    bed_id: b.bed_id,
    label: b.bed_label,
    where: `${b.room_label} · ${b.unit_name}`,
    state: 'free',
  };
}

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

/**
 * The correction form's shape.
 *
 * The create draft plus `notes`: a ward correcting a dossier has something to
 * write down, whereas the create path is inventing a person it knows nothing
 * about yet. Nullable fields are held as plain strings here and turned into
 * `null` on save — an emptied box is a deliberate removal, and the server
 * reads `""` as a value that was set, not one taken away.
 */
interface EditDraft {
  external_ref: string;
  first_name: string;
  last_name: string;
  sex: PatientView['sex'];
  birth_date: string;
  phone: string;
  specialty_id: string;
  mobility_level: MobilityLevel;
  notes: string;
}

function draftFromPatient(p: PatientView): EditDraft {
  return {
    external_ref: p.external_ref,
    first_name: p.first_name,
    last_name: p.last_name,
    sex: p.sex,
    birth_date: p.birth_date,
    // The three the dossier can genuinely hold nothing in. `null` becomes an
    // empty box here and goes back out as `null`, so "cleared" survives the
    // round trip instead of turning into an empty string.
    phone: p.phone ?? '',
    specialty_id: p.specialty_id ?? '',
    mobility_level: p.mobility_level,
    notes: p.notes ?? '',
  };
}

export function EntriesPage({ boot, user }: Props) {
  const { t } = useTranslation();
  // Correction is coordinator and up; removal is admin only. The server is
  // deliberately stricter on the delete than on the edit, and a button that
  // can only ever come back 403 is worse than no button at all.
  const canEdit = atLeast(user.role, 'unit_coordinator');
  const canDelete = user.role === 'admin';
  const [query, setQuery] = useState('');
  const [patients, setPatients] = useState<PatientView[]>([]);
  const [patient, setPatient] = useState<PatientView | null>(null);
  // The dossier being corrected is held apart from the one being admitted:
  // fixing a name must not disturb an admission already under way on screen,
  // and the edit modal has to survive being opened from the result list while
  // nothing else on the page moves.
  const [editing, setEditing] = useState<PatientView | null>(null);
  const [beds, setBeds] = useState<AvailableBed[]>([]);
  const [bed, setBed] = useState<BedChoice | null>(null);
  // 'suggested' is the engine's ranked list. 'manual' is every bed in the
  // périmètre whatever its state, so the operator can name the frame they
  // actually want. The mode changes where the bed comes from, never what gets
  // checked against it.
  const [bedMode, setBedMode] = useState<'suggested' | 'manual'>('suggested');
  const [manualUnits, setManualUnits] = useState<UnitBoard[]>([]);
  const [manualQuery, setManualQuery] = useState('');
  const [manualLoading, setManualLoading] = useState(false);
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

  // The ward as it will look at the moment of this admission, not as it looks
  // while the form happens to be open. Reading the live board to place someone
  // for tomorrow is how a ward points at a bed its last occupant has not yet
  // left, so the manual picker is asked at the admission's own hour and the
  // rule matrix judges the bed there.
  const loadManualBeds = useCallback(async () => {
    setManualLoading(true);
    try {
      const allowed = new Set(scopeUnitIds(scope, boot));
      const board = await api.cockpit(inputToIso(startRef.current, tz));
      setManualUnits(board.boards.filter((u) => allowed.has(u.unit_id)));
    } catch (e) {
      setError(String(e));
    } finally {
      setManualLoading(false);
    }
  }, [scope, boot, tz]);

  // Fetched on entering manual mode rather than up front: it may never be used,
  // and a whole ward board is not something to pull on every page load.
  useEffect(() => {
    if (bedMode === 'manual') void loadManualBeds();
  }, [bedMode, loadManualBeds]);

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

  // Grouped by unit then room, because a hand-pick is made by walking the ward
  // in your head — « CAR, chambre 12, le lit du fond » — not by scanning a
  // flat list of a hundred and twenty-nine labels looking for one of them.
  const manualGroups = useMemo(() => {
    const q = manualQuery.trim().toLowerCase();
    const groups: {
      unitId: string;
      unitLabel: string;
      rooms: { roomId: string; roomLabel: string; beds: BedChoice[] }[];
    }[] = [];
    for (const u of manualUnits) {
      const rooms: { roomId: string; roomLabel: string; beds: BedChoice[] }[] = [];
      for (const r of u.rooms) {
        const beds = r.beds.filter((b) => !q || `${b.label} ${r.label} ${u.name} ${u.code}`.toLowerCase().includes(q));
        if (beds.length === 0) continue;
        rooms.push({
          roomId: r.room_id,
          roomLabel: r.label,
          beds: beds.map((b) => ({
            bed_id: b.bed_id,
            label: b.label,
            where: `${r.label} · ${u.name}`,
            state: b.state,
            occupant: b.patient?.display ?? null,
          })),
        });
      }
      if (rooms.length > 0) groups.push({ unitId: u.unit_id, unitLabel: `${u.code} — ${u.name}`, rooms });
    }
    return groups;
  }, [manualUnits, manualQuery]);

  const manualCount = useMemo(
    () => manualGroups.reduce((n, g) => n + g.rooms.reduce((m, r) => m + r.beds.length, 0), 0),
    [manualGroups],
  );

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

  // The list the operator is looking at has to be right after a write, and
  // the honest way to get there is the same query the search box already
  // issued — not a guess about which visible rows a rename or a re-reference
  // touched. A row that no longer matches the query disappearing is the search
  // telling the truth, not a bug.
  const refreshPatients = useCallback(async () => {
    if (query.trim().length < 2) return;
    try {
      setPatients(await api.patients(query));
    } catch (e) {
      setError(String(e));
    }
  }, [query]);

  // Whether a dossier may actually go is the server's call, not ours: one
  // stay, meal order or visit ever recorded against it makes the row
  // undeletable, and none of that is visible from `PatientView`. So the
  // button stays live for an admin, the confirm makes them mean it, and the
  // refusal is passed through exactly as written rather than paraphrased.
  async function removePatient(p: PatientView) {
    const name = `${p.first_name} ${p.last_name} (${p.external_ref})`;
    if (!window.confirm(t('entries.deleteConfirm', { name }))) return;
    setBusy(true);
    setError(null);
    try {
      await api.deletePatient(p.id);
      setPatients((prev) => prev.filter((x) => x.id !== p.id));
      setPatient((cur) => (cur && cur.id === p.id ? null : cur));
      setDone(t('entries.deleted', { name }));
    } catch (e) {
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
      // Back to the engine's list for the next one. Manual mode was an answer
      // to this admission, not a standing setting for the shift.
      setBedMode('suggested');
      setManualQuery('');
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
          if (bedMode === 'manual') void loadManualBeds();
        }}
        busy={busy || manualLoading}
        actions={<ExportButton dataset="patients" />}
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
                  {/* The row itself picks the patient, so the actions have to
                      stop the click dead — including in the gap between the
                      two buttons, where a stray click would otherwise select
                      someone mid-correction. */}
                  {(canEdit || canDelete) && (
                    <td
                      style={{ textAlign: 'right', whiteSpace: 'nowrap' }}
                      onClick={(e) => e.stopPropagation()}
                    >
                      {canEdit && (
                        <button
                          type="button"
                          className="ghost small"
                          disabled={busy}
                          title={t('entries.editPatient')}
                          onClick={(e) => {
                            e.stopPropagation();
                            setEditing(p);
                          }}
                        >
                          {t('common.edit')}
                        </button>
                      )}
                      {canDelete && (
                        <button
                          type="button"
                          className="ghost small danger"
                          disabled={busy}
                          title={t('entries.deletePatientHint')}
                          onClick={(e) => {
                            e.stopPropagation();
                            void removePatient(p);
                          }}
                        >
                          {t('common.delete')}
                        </button>
                      )}
                    </td>
                  )}
                </tr>
              ))}
            </tbody>
          </table>
        )}

        {/* Nobody matching is not the end of the road, and neither is not having
            looked. An admission can start from a bed, or from a walk-in with no
            record anywhere in the house, so opening a dossier is offered whether
            or not a search was ever tried. */}
        {!patient && !creating && (
          <div style={{ marginTop: '0.75rem' }}>
            {query.trim().length >= 2 && patients.length === 0 && (
              <p className="muted">{t('entries.noMatch')}</p>
            )}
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

          <h3 style={{ marginTop: '1rem' }}>{t('entries.pickBed')}</h3>

          {/* Two ways to the same commit. The engine's ranking is the default
              because it is right more often than a person guessing; manual is
              there for the times the ward knows something the matrix does not.
              Both end at the same evaluate/acknowledge pass. */}
          <div className="tabs">
            <button
              type="button"
              className={bedMode === 'suggested' ? 'active' : ''}
              onClick={() => setBedMode('suggested')}
            >
              {t('entries.modeSuggested')}
              {beds.length > 0 ? ` (${beds.length})` : ''}
            </button>
            <button
              type="button"
              className={bedMode === 'manual' ? 'active' : ''}
              onClick={() => setBedMode('manual')}
            >
              {t('entries.modeManual')}
            </button>
          </div>

          {bedMode === 'suggested' && (
            <>
              {beds.length > 0 && (
                <SummaryStrip
                  stats={[
                    { value: beds.length, label: t('entries.bedsOffered') },
                    { value: offeredUnits, label: t('entries.unitsOffered') },
                  ]}
                />
              )}
              {beds.length === 0 ? (
                <div className="empty">
                  {t('entries.noBedSuggested')}{' '}
                  <button type="button" className="link" onClick={() => setBedMode('manual')}>
                    {t('entries.tryManual')}
                  </button>
                </div>
              ) : (
                <table>
                  <thead>
                    <tr>
                      <th>{t('common.bed')}</th>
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
                              onChange={() => setBed(fromAvailableBed(b))}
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
            </>
          )}

          {bedMode === 'manual' && (
            <>
              <input
                value={manualQuery}
                onChange={(e) => setManualQuery(e.target.value)}
                placeholder={t('entries.manualSearchPlaceholder')}
                style={{ marginBottom: '0.7rem' }}
              />
              {manualLoading && <div className="muted">{t('common.loading')}</div>}
              {!manualLoading && manualCount === 0 && (
                <div className="empty">{t('entries.noBedsInScope')}</div>
              )}
              {!manualLoading && manualCount > 0 && (
                <div className="manual-pick">
                  {manualGroups.map((g) => (
                    <div key={g.unitId} className="manual-unit">
                      <div className="manual-unit-head">{g.unitLabel}</div>
                      {g.rooms.map((r) => (
                        <div key={r.roomId} className="manual-room">
                          <span className="manual-room-label">{r.roomLabel}</span>
                          <div className="tag-list">
                            {r.beds.map((b) => (
                              <label
                                key={b.bed_id}
                                className={`manual-bed${
                                  bed?.bed_id === b.bed_id ? ' selected' : ''
                                }`}
                              >
                                <input
                                  type="radio"
                                  name="bed"
                                  checked={bed?.bed_id === b.bed_id}
                                  onChange={() => setBed(b)}
                                />
                                <span>{b.label}</span>
                                {b.state && (
                                  <span className={`bed-chip ${b.state}`}>
                                    {t(`bed.${b.state}`)}
                                  </span>
                                )}
                                {b.occupant && <span className="muted">{b.occupant}</span>}
                              </label>
                            ))}
                          </div>
                        </div>
                      ))}
                    </div>
                  ))}
                </div>
              )}
            </>
          )}

          {/* Saying out loud what was pointed at, and whether it is free. The
              evaluation will say it too, but a beat later and as a refusal;
              this way the operator sees it while it is still their own choice. */}
          {bed && (
            <p
              className="muted"
              style={
                bed.state && bed.state !== 'free' ? { color: 'var(--severity-warn)' } : undefined
              }
            >
              {bed.state && bed.state !== 'free'
                ? t('entries.manualNotFree', {
                    bed: bed.label,
                    state: t(`bed.${bed.state}`),
                    where: bed.where,
                  })
                : t('entries.bedChosen', { bed: bed.label, where: bed.where })}
            </p>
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

      {editing && (
        <EditPatientModal
          boot={boot}
          patient={editing}
          onClose={() => setEditing(null)}
          onSaved={(saved) => {
            setEditing(null);
            setDone(t('entries.updated'));
            // Patched locally first so the row is right even when the query
            // was too short to re-run, then re-read so the list is the
            // server's answer rather than our copy of it.
            setPatients((prev) => prev.map((p) => (p.id === saved.id ? saved : p)));
            // The selected patient is the one an admission is being built
            // around. Replacing it re-runs the bed query against the
            // corrected specialty, which is the point.
            setPatient((cur) => (cur && cur.id === saved.id ? saved : cur));
            void refreshPatients();
          }}
        />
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

/**
 * The dossier correction form.
 *
 * Mirrors the create form's field order with `pe-` ids rather than `np-`:
 * both forms can be open in the same session, and a duplicated DOM id makes
 * a label point at the wrong box.
 *
 * What the form cannot do is as deliberate as what it can. `sex` and
 * `birth_date` drive room eligibility — sex against the room's policy, birth
 * date through the age band against what the unit admits — so while the
 * patient holds a bed they are shut here instead of left open to fail. The
 * save leaves them out of the body entirely: omitting is the server's "keep
 * what you have", so a field this form could not touch never becomes a write
 * it might refuse.
 */
function EditPatientModal({
  boot,
  patient,
  onClose,
  onSaved,
}: {
  boot: Bootstrap;
  patient: PatientView;
  onClose: () => void;
  onSaved: (saved: PatientView) => void;
}) {
  const { t } = useTranslation();
  const [draft, setDraft] = useState<EditDraft>(() => draftFromPatient(patient));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const frozen = !!patient.current_bed;

  // The three the server refuses blank — `non_blank` on the reference and on
  // both names. `birth_date` needs a guard the create form's comment does not
  // cover: the date box clears to `""` with one click on its ×, the column is
  // NOT NULL because the age is read off it, and there is no way to say
  // "clear it" — so an empty box is a mistake, not a request, and the 400
  // that answers it is better held here than delivered after the click.
  // `sex` has no such problem: the select always carries a value.
  const canSave =
    !!draft.external_ref.trim() &&
    !!draft.first_name.trim() &&
    !!draft.last_name.trim() &&
    (frozen || !!draft.birth_date);

  async function save() {
    if (!canSave) return;
    setBusy(true);
    setError(null);
    try {
      const body: Record<string, unknown> = {
        external_ref: draft.external_ref.trim(),
        first_name: draft.first_name.trim(),
        last_name: draft.last_name.trim(),
        mobility_level: draft.mobility_level,
        // An emptied box means "take that away", and `""` is not how that is
        // said here — it would store an empty string where the column should
        // read null. `null` is the verb.
        phone: draft.phone.trim() || null,
        notes: draft.notes.trim() || null,
        specialty_id: draft.specialty_id || null,
      };
      if (!frozen) {
        body.sex = draft.sex;
        body.birth_date = draft.birth_date;
      }
      onSaved(await api.updatePatient(patient.id, body));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>
            {t('entries.editPatient')} — {patient.first_name} {patient.last_name}
          </h2>
        </div>
        <div className="modal-body stack">
          {error && <p className="error-text">{error}</p>}

          <div className="grid-controls">
            <div>
              <label htmlFor="pe-ref">{t('entries.ref')}</label>
              <input
                id="pe-ref"
                value={draft.external_ref}
                onChange={(e) => setDraft({ ...draft, external_ref: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="pe-first">{t('entries.firstName')}</label>
              <input
                id="pe-first"
                value={draft.first_name}
                onChange={(e) => setDraft({ ...draft, first_name: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="pe-last">{t('entries.lastName')}</label>
              <input
                id="pe-last"
                value={draft.last_name}
                onChange={(e) => setDraft({ ...draft, last_name: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="pe-sex">{t('availability.sex')}</label>
              <select
                id="pe-sex"
                value={draft.sex}
                disabled={frozen || busy}
                onChange={(e) => setDraft({ ...draft, sex: e.target.value as PatientView['sex'] })}
              >
                <option value="female">{t('sex.female')}</option>
                <option value="male">{t('sex.male')}</option>
                <option value="other">{t('sex.other')}</option>
              </select>
            </div>
            <div>
              <label htmlFor="pe-birth">{t('entries.birthDate')}</label>
              <input
                id="pe-birth"
                type="date"
                value={draft.birth_date}
                disabled={frozen || busy}
                onChange={(e) => setDraft({ ...draft, birth_date: e.target.value })}
              />
            </div>
            <div>
              <label htmlFor="pe-phone">
                {t('entries.phone')} <span className="muted">({t('common.optional')})</span>
              </label>
              <input
                id="pe-phone"
                type="tel"
                value={draft.phone}
                onChange={(e) => setDraft({ ...draft, phone: e.target.value })}
              />
            </div>
            {boot.specialties.length > 0 && (
              <div>
                <label htmlFor="pe-spec">
                  {t('availability.specialty')} <span className="muted">({t('common.optional')})</span>
                </label>
                <select
                  id="pe-spec"
                  value={draft.specialty_id}
                  disabled={busy}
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
              <label htmlFor="pe-mob">{t('mobility.label')}</label>
              <MobilitySelect
                id="pe-mob"
                value={draft.mobility_level}
                disabled={busy}
                onChange={(level) => setDraft({ ...draft, mobility_level: level })}
              />
              <span className="muted">{t('mobility.hint')}</span>
            </div>
            <div>
              <label htmlFor="pe-notes">
                {t('common.notes')} <span className="muted">({t('common.optional')})</span>
              </label>
              <textarea
                id="pe-notes"
                rows={3}
                value={draft.notes}
                onChange={(e) => setDraft({ ...draft, notes: e.target.value })}
              />
            </div>
          </div>

          {/* Said rather than enforced by a failed request. The bed is the
              reason these two are locked, so the way to unlock them is named
              with it. */}
          {frozen && <p className="muted">{t('entries.frozenWhileBed')}</p>}
        </div>
        <div className="modal-foot">
          <button onClick={onClose}>{t('common.cancel')}</button>
          <button className="primary" disabled={!canSave || busy} onClick={() => void save()}>
            {t('common.save')}
          </button>
        </div>
      </div>
    </div>
  );
}
