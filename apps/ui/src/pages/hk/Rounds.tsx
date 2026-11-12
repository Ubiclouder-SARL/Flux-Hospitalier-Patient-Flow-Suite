/**
 * Housekeeping worklist.
 *
 * The crew's whole screen: jobs in the order they arrived, the checklist
 * inline rather than behind a modal, and one button per state transition.
 *
 * The sign-off control is disabled while a required item is unticked and names
 * the missing items next to itself. The server refuses the same way, but a
 * refusal that only appears after the click costs someone a wasted trip across
 * the ward — so the reason is shown before it, from the same `outstanding`
 * count the server computed.
 *
 * A supervisor can also raise a clean themselves ("room 214 is soiled, go
 * now"). The form posts to the same endpoint the discharge pipeline uses, so
 * a reported job enters the same state machine, lands in the same list and is
 * counted by the same strip as an automatic one.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, HkTurnover, HkTurnoverState } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, scopeUnitIds, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/**
 * States worth working from. `released` and `aborted` are history.
 *
 * `inspected` used to be listed here and is not a state a job can be in: a
 * passing inspection releases in the same call, so nothing ever lands there.
 * Asking the API for it just asked for a row that cannot exist.
 */
const WORK_STATES = 'dirty,in_progress,cleaned';

/**
 * What the state filter offers, in pipeline order.
 *
 * Typed as `HkTurnoverState[]` on purpose. The filter used to be a bare array
 * of string literals, so when `inspected` stopped existing the compiler had
 * nothing to say about it and the dropdown went on offering it — labelled with
 * the raw `hk.state.inspected` key, because the translation had been retired
 * along with the state. A retired state should break a build, not a screen.
 *
 * History is offered alongside the working states: a supervisor checking what
 * was signed off today needs the list, not just the count the board gives.
 */
const FILTER_STATES: HkTurnoverState[] = [
  'dirty',
  'in_progress',
  'cleaned',
  'released',
  'aborted',
];

/** The kinds the backend accepts on a manual create. */
const TURNOVER_KINDS = ['standard', 'terminal', 'discharge', 'scheduled'];

/** A room with its unit and beds, flattened off the cockpit for the picker. */
interface RoomOption {
  room_id: string;
  label: string;
  unit_id: string;
  unit_name: string;
  beds: { bed_id: string; label: string; occupied: boolean }[];
}

/** Which transition button a job offers right now, if any. */
function actionFor(state: HkTurnoverState): 'start' | 'signoff' | 'inspect' | null {
  if (state === 'dirty') return 'start';
  if (state === 'in_progress') return 'signoff';
  if (state === 'cleaned') return 'inspect';
  return null;
}

/**
 * A job that can still be worked on.
 *
 * A released or aborted job is a record, not a task: its checklist is what
 * somebody signed against, and ticking a box afterwards would rewrite the
 * evidence an inspection rests on.
 */
function isLive(state: HkTurnoverState): boolean {
  return state === 'dirty' || state === 'in_progress' || state === 'cleaned';
}

export function HkRoundsPage({ boot }: Props) {
  const { t } = useTranslation();
  const [jobs, setJobs] = useState<HkTurnover[]>([]);
  const [stateFilter, setStateFilter] = useState('');
  const [unitFilter, setUnitFilter] = useState('');
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [rooms, setRooms] = useState<RoomOption[]>([]);
  const [roomId, setRoomId] = useState('');
  const [bedId, setBedId] = useState('');
  const [kind, setKind] = useState('standard');
  const [note, setNote] = useState('');
  const [created, setCreated] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const load = useCallback(async () => {
    try {
      setJobs(
        await api.hygiene.turnovers({
          state: stateFilter || WORK_STATES,
          units: unitFilter ? scopeUnitIds(unitFilter, boot).join(',') : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [stateFilter, unitFilter, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  // Another crew member ticking a room is this screen's business immediately.
  useLive(liveMatcher(boot, 'hygiene', () => void load(), ['bed.']), () => void load());

  /**
   * The strip counts the jobs actually on screen, so it never disagrees with
   * the list under it. `outstanding` is the one that earns the warning: it is
   * the same number the server refuses sign-off on, so a crew that leaves it
   * non-zero has a job it cannot close.
   */
  const counts = useMemo(() => {
    const c = { dirty: 0, in_progress: 0, cleaned: 0, outstanding: 0 };
    for (const j of jobs) {
      if (j.state === 'dirty') c.dirty += 1;
      else if (j.state === 'in_progress') c.in_progress += 1;
      else if (j.state === 'cleaned') c.cleaned += 1;
      c.outstanding += j.outstanding;
    }
    return c;
  }, [jobs]);

  async function run(id: string, fn: () => Promise<unknown>) {
    setBusy(id);
    try {
      await fn();
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function toggle(job: HkTurnover, code: string, checked: boolean) {
    setBusy(job.id);
    try {
      await api.hygiene.check(job.id, code, checked);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  /**
   * Open the supervisor's manual report. The room list comes from the cockpit
   * — the same bed inventory every other screen reads — so the picker cannot
   * disagree with the board about what exists or who is lying in it.
   */
  async function openForm() {
    setCreating(true);
    setCreated(null);
    try {
      const cockpit = await api.cockpit();
      setRooms(
        cockpit.boards.flatMap((board) =>
          board.rooms.map((room) => ({
            room_id: room.room_id,
            label: room.label,
            unit_id: board.unit_id,
            unit_name: board.name,
            beds: room.beds.map((b) => ({
              bed_id: b.bed_id,
              label: b.label,
              occupied: b.state === 'occupied',
            })),
          })),
        ),
      );
    } catch (e) {
      setError(String(e));
    }
  }

  /** Only rooms inside the chosen périmètre — the same predicate the list uses. */
  const visibleRooms = useMemo(
    () => rooms.filter((r) => unitInScope(unitFilter, r.unit_id, boot)),
    [rooms, unitFilter, boot],
  );
  const selectedRoom = visibleRooms.find((r) => r.room_id === roomId) ?? null;
  const selectedBed = selectedRoom?.beds.find((b) => b.bed_id === bedId) ?? null;

  async function submit() {
    if (!selectedRoom) return;
    setSubmitting(true);
    try {
      await api.hygiene.create({
        room_id: selectedRoom.room_id,
        bed_id: bedId || null,
        kind,
        note: note.trim() || null,
      });
      setCreated(t('hk.rounds.created'));
      setCreating(false);
      setRoomId('');
      setBedId('');
      setNote('');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setSubmitting(false);
    }
  }

  const missing = (j: HkTurnover) =>
    j.checks.filter((c) => c.required && !c.checked).map((c) => c.label);

  return (
    <>
      <div className="page-head">
        <h1>{t('hk.rounds.title')}</h1>
        <div className="controls">
          <button className="primary" disabled={creating} onClick={() => void openForm()}>
            {t('hk.rounds.create')}
          </button>
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="turnovers" units={exportUnits(unitFilter, boot)} />}
      >
        <div className="filter-group">
          <label htmlFor="rnd-state">{t('common.state')}</label>
          <select id="rnd-state" value={stateFilter} onChange={(e) => setStateFilter(e.target.value)}>
            <option value="">{t('hk.rounds.allStates')}</option>
            {FILTER_STATES.map((s) => (
              <option key={s} value={s}>
                {t(`hk.state.${s}`)}
              </option>
            ))}
          </select>
        </div>
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="rnd-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {created && <p className="ok-text">{created}</p>}

      {creating && (
        <div className="card">
          <h2>{t('hk.rounds.newTurnover')}</h2>
          <div className="menu-form-row">
            <div className="filter-group">
              <label htmlFor="hk-new-room">{t('hk.rounds.pickRoom')}</label>
              <select
                id="hk-new-room"
                value={roomId}
                onChange={(e) => {
                  setRoomId(e.target.value);
                  setBedId('');
                }}
              >
                <option value="">—</option>
                {visibleRooms.map((r) => (
                  <option key={r.room_id} value={r.room_id}>
                    {r.label} · {r.unit_name}
                  </option>
                ))}
              </select>
            </div>

            <div className="filter-group">
              <label htmlFor="hk-new-bed">{t('hk.rounds.pickBed')}</label>
              <select
                id="hk-new-bed"
                value={bedId}
                disabled={!selectedRoom}
                onChange={(e) => setBedId(e.target.value)}
              >
                <option value="">—</option>
                {(selectedRoom?.beds ?? []).map((b) => (
                  <option key={b.bed_id} value={b.bed_id}>
                    {b.label}
                  </option>
                ))}
              </select>
              {selectedRoom && !bedId && <p className="muted">{t('hk.rounds.wholeRoom')}</p>}
              {selectedBed?.occupied && (
                <p className="hk-missing">
                  <Icon name="warn" size={13} /> {t('bed.occupied')}
                </p>
              )}
            </div>

            <div className="filter-group">
              <label htmlFor="hk-new-kind">{t('hk.rounds.kindLabel')}</label>
              <select id="hk-new-kind" value={kind} onChange={(e) => setKind(e.target.value)}>
                {TURNOVER_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {t(`hk.kind.${k}`)}
                  </option>
                ))}
              </select>
            </div>

            <div className="filter-group">
              <label htmlFor="hk-new-note">{t('hk.rounds.note')}</label>
              <textarea
                id="hk-new-note"
                rows={2}
                value={note}
                onChange={(e) => setNote(e.target.value)}
              />
            </div>
          </div>

          <div className="hk-actions">
            <button
              className="primary"
              disabled={submitting || !selectedRoom}
              onClick={() => void submit()}
            >
              {t('hk.rounds.create')}
            </button>
            <button className="ghost" disabled={submitting} onClick={() => setCreating(false)}>
              {t('hk.rounds.abort')}
            </button>
            {!selectedRoom && <span className="hk-missing">{t('hk.rounds.pickRoom')}</span>}
          </div>
        </div>
      )}

      <SummaryStrip
        stats={[
          { value: counts.dirty, label: t('hk.state.dirty') },
          { value: counts.in_progress, label: t('hk.state.in_progress') },
          { value: counts.cleaned, label: t('hk.state.cleaned') },
          {
            value: counts.outstanding,
            label: t('hk.rounds.outstandingShort'),
            tone: counts.outstanding > 0 ? 'warn' : 'default',
          },
        ]}
      />

      {jobs.length === 0 ? (
        <div className="card">
          <div className="empty">{t('hk.rounds.empty')}</div>
        </div>
      ) : (
        jobs.map((j) => {
          const expanded = open[j.id] ?? j.state === 'in_progress';
          const gone = missing(j);
          const action = actionFor(j.state);
          return (
            <div className="card hk-job" key={j.id}>
              <div className="hk-job-head">
                <button
                  className="hk-expand ghost"
                  onClick={() => setOpen((o) => ({ ...o, [j.id]: !expanded }))}
                  aria-expanded={expanded}
                >
                  <Icon name={expanded ? 'chevron-down' : 'chevron-right'} size={15} />
                  <strong>{j.room_label}</strong>
                  {j.bed_label ? ` · ${j.bed_label}` : ` · ${t('hk.rounds.wholeRoom')}`}
                </button>

                <span className={`hk-state ${j.state}`}>{t(`hk.state.${j.state}`)}</span>
                <span className="hk-kind">{t(`hk.kind.${j.kind}`)}</span>
                <span className="muted">{j.unit_name}</span>

                {j.outstanding > 0 && (
                  <span className="hk-outstanding">
                    {t('hk.rounds.outstanding', { count: j.outstanding })}
                  </span>
                )}
              </div>

              {j.departed_patient && (
                <p className="muted hk-departed">
                  {t('hk.rounds.departed')}: {j.departed_patient}
                </p>
              )}

              {expanded && (
                <ul className="hk-checklist">
                  {j.checks.map((c) => (
                    <li key={c.code} className={c.checked ? 'done' : undefined}>
                      <label>
                        <input
                          type="checkbox"
                          checked={c.checked}
                          disabled={busy === j.id || !isLive(j.state)}
                          onChange={(e) => void toggle(j, c.code, e.target.checked)}
                        />
                        <span className="hk-item-label">{c.label}</span>
                        {c.required && <span className="hk-required">{t('hk.rounds.required')}</span>}
                        {c.checked && c.checked_by && (
                          <span className="muted hk-by">
                            {c.checked_by} · {new Date(c.checked_at!).toLocaleTimeString()}
                          </span>
                        )}
                      </label>
                    </li>
                  ))}
                </ul>
              )}

              <div className="hk-actions">
                {action === 'start' && (
                  <button
                    disabled={busy === j.id}
                    onClick={() => void run(j.id, () => api.hygiene.start(j.id))}
                  >
                    {t('hk.rounds.start')}
                  </button>
                )}

                {action === 'signoff' && (
                  <button
                    disabled={busy === j.id || gone.length > 0}
                    title={gone.length ? t('hk.rounds.signOffBlocked') : undefined}
                    onClick={() => void run(j.id, () => api.hygiene.cleaned(j.id))}
                  >
                    {t('hk.rounds.signOff')}
                  </button>
                )}

                {action === 'inspect' && (
                  <>
                    <button
                      disabled={busy === j.id}
                      onClick={() => void run(j.id, () => api.hygiene.inspect(j.id, true))}
                    >
                      {t('hk.rounds.inspectPass')}
                    </button>
                    <button
                      className="danger"
                      disabled={busy === j.id}
                      onClick={() => void run(j.id, () => api.hygiene.inspect(j.id, false))}
                    >
                      {t('hk.rounds.inspectFail')}
                    </button>
                  </>
                )}

                {isLive(j.state) && (
                  <button
                    className="ghost"
                    disabled={busy === j.id}
                    onClick={() => void run(j.id, () => api.hygiene.abort(j.id))}
                  >
                    {t('hk.rounds.abort')}
                  </button>
                )}

                {gone.length > 0 && action === 'signoff' && (
                  <span className="hk-missing">{gone.join(', ')}</span>
                )}
              </div>
            </div>
          );
        })
      )}
    </>
  );
}
