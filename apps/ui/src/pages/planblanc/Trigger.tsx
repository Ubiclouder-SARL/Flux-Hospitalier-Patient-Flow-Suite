/**
 * Déclenchement — start and end the surge plan.
 *
 * One screen holds both ends because they belong to the same person at the
 * same moment: whoever decides to open the surge is whoever has to be able
 * to close it, and making them find the lift on a different page is how a
 * crisis gets left running.
 *
 * The supply scan is split into three columns on purpose. Filling headroom
 * uses a place the building already says exists. Converting re-describes a
 * room — a corridor becomes a bay — so it is a separate, deliberate tick
 * with the previous capacity shown next to it. Reactivating is neither: it
 * is a bed the hospital already had and switched off. A single "beds
 * available" number would hide which of the three is being asked for, and
 * after the crisis those three undo differently.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, scopeUnitIds } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';
import type {
  Bootstrap,
  CurrentUser,
  ModuleView,
  PbActivation,
  PbLiftReport,
  PbOpenReport,
  PbOpenedBedRow,
  PbSupply,
} from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

/**
 * May this user command the surge?
 *
 * Mirrors the server's check rather than trusting the nav to have hidden the
 * button: the role string is what matters, and a grant to work the recall
 * list is not a licence to stand up beds.
 */
export function canCommand(user: CurrentUser, module?: ModuleView): boolean {
  if (user.role === 'admin') return true;
  return module?.granted_role === 'crisis_manager';
}

interface RoomPick {
  /** New beds to stand up (added). */
  beds: string;
  /** Existing switched-off beds to bring back (transformed), by count:
   * the ids are taken from the room's own list when the request is sent. */
  transform: string;
  selected: boolean;
}

export function PbTriggerPage({ boot, user, module }: Props) {
  const { t } = useTranslation();
  const [activation, setActivation] = useState<PbActivation | null>(null);
  const [supply, setSupply] = useState<PbSupply | null>(null);
  const [scope, setScope] = useState('');
  const [reason, setReason] = useState('');
  // Plan facts stated at the trigger, next to the reason: how many beds the
  // plan is opened for, who commands it, when it really started. They belong
  // to the plan from its first second; the end date comes later, at the lift.
  const [createBeds, setCreateBeds] = useState('');
  const [createCommander, setCreateCommander] = useState('');
  const [createSince, setCreateSince] = useState('');
  const [liftReason, setLiftReason] = useState('');
  const [picks, setPicks] = useState<Record<string, RoomPick>>({});
  // Two sheets, one screen: the rooms that could still be added, and the
  // rooms the operator has actually picked. Rows move between them with a
  // single tick, which is what makes a long ward list workable.
  const [tab, setTab] = useState<'available' | 'selected'>('available');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Two reports, not one union. An open report and a lift report answer
  // different questions and are read at different moments; holding both in
  // one slot means narrowing it at every read and losing the fields the
  // narrowing cannot see.
  const [openReport, setOpenReport] = useState<PbOpenReport | null>(null);
  const [liftReport, setLiftReport] = useState<PbLiftReport | null>(null);
  // The surge beds the viewed plan owns, open ones only. The "plan blanc en
  // cours" card reads them so the card is visibly the product of the picks
  // made on this screen, and it updates the moment more beds are opened.
  const [surgeBeds, setSurgeBeds] = useState<PbOpenedBedRow[]>([]);
  // Recent activations, so the running plan can be picked out of the list
  // and a finished one consulted without leaving the screen.
  const [activations, setActivations] = useState<PbActivation[]>([]);
  const [viewId, setViewId] = useState('');
  // Beds are read on their own so the card can be re-read the moment the
  // picks on this screen change what the plan owns — the plan id alone
  // never changes while the crisis runs.
  const [bedTick, setBedTick] = useState(0);
  // Inline editing of the running plan's facts (reason, beds, commander, hour).
  // Only one plan can be edited at a time, and only the active one.
  const [editing, setEditing] = useState(false);
  const [editReason, setEditReason] = useState('');
  const [editCommander, setEditCommander] = useState('');
  const [editBeds, setEditBeds] = useState('');
  const [editWhen, setEditWhen] = useState('');
  // The "Nouveau plan blanc" dialog: lift (when one runs), then create.
  const [newOpen, setNewOpen] = useState(false);

  useEffect(() => {
    if (!newOpen) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setNewOpen(false);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [newOpen]);

  const command = canCommand(user, module);

  // The whole hospital is fetched and the scope is applied here rather than
  // sent as a query. The scope control selects a building or a pole as
  // readily as a unit, and a server that only understands units would
  // quietly ignore the other two — which reads as "this building has no
  // surge capacity" rather than "I did not understand the question".
  const load = useCallback(async () => {
    try {
      const [a, s, acts] = await Promise.all([
        api.planblanc.current(),
        api.planblanc.supply(),
        api.planblanc.activations(10),
      ]);
      setActivation(a);
      setSupply(s);
      // Newest first, whatever the server's order: the list is read top-down
      // and the default selection below is "the first one" — the most recent
      // plan must be what greets the operator.
      const sorted = [...acts].sort((x, y) => y.triggered_at.localeCompare(x.triggered_at));
      setActivations(sorted);
      // Keep the operator's pick across refreshes; only fall back when the
      // viewed plan genuinely vanished from the list.
      setViewId((prev) =>
        prev && sorted.some((x) => x.id === prev) ? prev : (a?.id ?? sorted[0]?.id ?? ''),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(
    liveMatcher(
      boot,
      'plan-blanc',
      () => void load(),
      ['bed.'],
    ),
    () => {
      void load();
      setBedTick((x) => x + 1);
    },
  );

  // The plan whose facts the card shows: the operator's pick, else the one
  // in progress, else the most recent. Actions — open beds, lift — always
  // work on the *active* plan, never on whatever is merely being read.
  const view = useMemo(
    () => activations.find((x) => x.id === viewId) ?? activation ?? activations[0] ?? null,
    [activations, viewId, activation],
  );

  useEffect(() => {
    if (!view) {
      setSurgeBeds([]);
      return;
    }
    let live = true;
    api.planblanc
      .beds(view.id)
      .then((b) => {
        if (live) setSurgeBeds(b.filter((row) => !row.closed_at));
      })
      .catch(() => {
        if (live) setSurgeBeds([]);
      });
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [view?.id, bedTick]);

  const rooms = useMemo(() => {
    const all = supply?.rooms ?? [];
    const ids = new Set(scopeUnitIds(scope, boot));
    return all.filter((r) => ids.has(r.unit_id));
  }, [supply, scope, boot]);

  // The scope doubles as a pre-selection: picking a unit, a pole or a
  // building arms every room it reveals that can take beds straight away —
  // every free place of them, which is what arming a ward for the surge
  // means. Rooms that would need a conversion wait for the deliberate tick,
  // and the hospital-wide view arms nothing: nobody means "every room in
  // the building" by simply opening the page.
  const lastScope = useRef('');
  useEffect(() => {
    if (!scope) {
      // Re-selecting the same scope re-arms: clearing is a reset.
      lastScope.current = '';
      return;
    }
    if (scope === lastScope.current) return;
    const armable = rooms.filter((r) => r.headroom > 0 || r.reactivables.length > 0);
    // The supply may still be loading; stay armed for the next render.
    if (armable.length === 0) return;
    lastScope.current = scope;
    setPicks(
      Object.fromEntries(armable.map((r) => [r.room_id, defaultPick(r)])),
    );
  }, [scope, rooms]);

  // Totals are recomputed from the scoped rooms rather than read off the
  // server's hospital-wide figures, so the strip above the table always
  // agrees with the table under it.
  // `convertible` is a per-room ceiling, not a quantity of beds, so summing
  // it across a hospital produces a figure nobody could open — 1 743 beds is
  // not a surge, it is an arithmetic accident. What the strip can honestly
  // count is how many rooms are still below their ceiling.
  const scoped = useMemo(
    () => ({
      headroom: rooms.reduce((a, r) => a + r.headroom, 0),
      convertibleRooms: rooms.filter((r) => r.convertible > 0).length,
      reactivatable: rooms.reduce((a, r) => a + r.reactivatable, 0),
    }),
    [rooms],
  );

  const pickFor = (roomId: string): RoomPick =>
    picks[roomId] ?? { beds: '', transform: '', selected: false };

  const setPick = (roomId: string, patch: Partial<RoomPick>) =>
    setPicks((p) => ({ ...p, [roomId]: { ...pickFor(roomId), ...patch } }));

  /** What ticking a room asks for without touching anything else: every
   * switched-off bed it owns gets brought back, every free place gets filled,
   * and a room with neither has one bed stood up in converted space — the
   * tick alone must always mean something. */
  const defaultPick = (r: (typeof rooms)[number]): RoomPick => ({
    beds: String(r.headroom > 0 ? r.headroom : r.reactivables.length > 0 ? 0 : 1),
    transform: String(r.reactivables.length),
    selected: true,
  });

  const dropPick = (roomId: string) =>
    setPicks((p) => {
      const next = { ...p };
      delete next[roomId];
      return next;
    });

  /** The rooms actually asked for, with what each one costs.
   *
   * Each room answers the request in two ways, and they cost different
   * things: `transform` brings back beds the room already owns and that are
   * switched off, `beds` stands up new ones — the first up to what exists,
   * the second up to the free places, and beyond them by converting the room.
   * Conversion is no longer a checkbox to discover: it is simply what asking
   * for more new beds than there are free places means.
   */
  const requested = useMemo(() => {
    const out: {
      room_id: string;
      room_label: string;
      unit_name: string;
      beds: number;
      transform: number;
      bedsTotal: number;
      headroom: number;
      convert: boolean;
      overLimit: boolean;
    }[] = [];
    for (const r of rooms) {
      const p = pickFor(r.room_id);
      const added = Math.max(parseInt(p.beds, 10) || 0, 0);
      const transform = Math.min(
        Math.max(parseInt(p.transform, 10) || 0, 0),
        r.reactivables.length,
      );
      if (added + transform <= 0) continue;
      out.push({
        room_id: r.room_id,
        room_label: r.room_label,
        unit_name: r.unit_name,
        beds: added,
        transform,
        bedsTotal: added + transform,
        headroom: r.headroom,
        convert: added > r.headroom,
        overLimit: added > r.headroom + r.convertible,
      });
    }
    return out;
  }, [rooms, picks]);

  const blocking = requested.filter((r) => r.overLimit);
  const totalAsked = requested.reduce((a, r) => a + r.bedsTotal, 0);

  // The stated number follows the selection as it changes — the operator
  // still has to face the field and confirm it, and a hand-typed number that
  // no longer matches the selection blocks the trigger rather than lying on
  // the plan.
  useEffect(() => {
    setCreateBeds(String(totalAsked));
  }, [totalAsked]);
  const bedsNum = parseInt(createBeds, 10);
  const bedsMissing = createBeds.trim() === '' || !Number.isFinite(bedsNum) || bedsNum < 0;
  const bedsMismatch = !bedsMissing && bedsNum !== totalAsked;
  const startInFuture =
    createSince !== '' && new Date(createSince).getTime() > Date.now() + 120_000;

  /** What the running plan owns, grouped by room: the card below shows it,
   * so the plan reads as the product of the picks made on this screen and
   * updates the moment more beds are opened here. */
  const planRooms = useMemo(() => {
    const byRoom: { room: string; unit: string; count: number; converted: boolean }[] = [];
    for (const b of surgeBeds) {
      const room = b.room_label ?? '—';
      const entry = byRoom.find((e) => e.room === room && e.unit === (b.unit_name ?? ''));
      if (entry) {
        entry.count += 1;
        if (b.source === 'open_space') entry.converted = true;
      } else {
        byRoom.push({
          room,
          unit: b.unit_name ?? '',
          count: 1,
          converted: b.source === 'open_space',
        });
      }
    }
    return byRoom;
  }, [surgeBeds]);

  /** The rooms the running plan already carries, as rows of the "selected"
   * sheet. They belong to the plan, so they can only leave it by closing
   * their surge beds — and a bed that carries a plan blanc patient cannot
   * close. The server enforces exactly this (`bed_in_use`); the lock here
   * is the same rule stated before the click, not after the error. */
  const planGroups = useMemo(() => {
    const gs: { room: string; unit: string; beds: PbOpenedBedRow[] }[] = [];
    for (const b of surgeBeds) {
      const room = b.room_label ?? '—';
      const unit = b.unit_name ?? '';
      let g = gs.find((x) => x.room === room && x.unit === unit);
      if (!g) {
        g = { room, unit, beds: [] };
        gs.push(g);
      }
      g.beds.push(b);
    }
    return gs.map((g) => ({
      ...g,
      locked: g.beds.some((b) => !b.bed_id || b.state === 'occupied' || b.state === 'reserved'),
    }));
  }, [surgeBeds]);

  // Bed accounting for the card: a surge bed is "used" when a patient or a
  // planned stay holds it; everything else is still available for arrivals.
  const surgeUsed = surgeBeds.filter(
    (b) => b.state === 'occupied' || b.state === 'reserved',
  ).length;

  const planRoomIds = useMemo(
    () => new Set(planGroups.map((g) => `${g.room}|${g.unit}`)),
    [planGroups],
  );

  async function removePlanRoom(g: (typeof planGroups)[number]) {
    if (!activation) return;
    setBusy(true);
    try {
      const open = g.beds.filter((b) => b.bed_id);
      const res = await Promise.allSettled(
        open.map((b) => api.planblanc.closeBed(activation.id, b.bed_id as string)),
      );
      const failed = res
        .filter((r) => r.status === 'rejected')
        .map((r) => String((r as PromiseRejectedResult).reason));
      setError(failed.length ? failed.join(' · ') : null);
      setBedTick((x) => x + 1);
      await load();
    } finally {
      setBusy(false);
    }
  }

  function openBody() {
    return {
      rooms: requested
        .filter((r) => r.beds > 0 && !r.overLimit)
        .map((r) => ({ room_id: r.room_id, beds: r.beds, convert: r.convert })),
      // The transformed beds are the room's own switched-off rows, taken in
      // the order the supply lists them: the operator asked for a count, the
      // ids follow.
      reactivate: requested.flatMap((r) => {
        const room = rooms.find((x) => x.room_id === r.room_id);
        return (room?.reactivables ?? []).slice(0, r.transform).map((b) => b.id);
      }),
    };
  }

  /** "Nouveau plan blanc" opens the creation form itself. Only one plan can
   * run at a time, so while one is running the form asks for the lift first
   * — inside the same dialog, in the order the operator has to act: unlock,
   * then create. */
  function newPlan() {
    setError(null);
    setNewOpen(true);
  }

  /** RFC-3339 → the local wall-clock string a datetime-local box expects. */
  function toLocalInput(iso: string) {
    const d = new Date(iso);
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(
      d.getHours(),
    )}:${pad(d.getMinutes())}`;
  }

  function startEdit() {
    if (!view) return;
    setEditReason(view.trigger_reason);
    setEditCommander(view.commander_name ?? '');
    setEditBeds(view.beds_requested === null ? '' : String(view.beds_requested));
    setEditWhen(toLocalInput(view.triggered_at));
    setEditing(true);
  }

  async function saveEdit() {
    if (!view || view.status !== 'active') return;
    setBusy(true);
    try {
      const body: {
        trigger_reason?: string;
        commander_name?: string;
        beds_requested?: number;
        triggered_at?: string;
      } = {};
      if (editReason.trim() && editReason.trim() !== view.trigger_reason)
        body.trigger_reason = editReason.trim();
      if (editCommander.trim() !== (view.commander_name ?? ''))
        body.commander_name = editCommander.trim();
      // The estimate is revised as the situation unfolds — but only a real
      // number counts. A blank box leaves the stated number untouched.
      const bedsTyped = editBeds.trim();
      if (bedsTyped !== '') {
        const beds = Number(bedsTyped);
        if (Number.isInteger(beds) && beds >= 0 && beds !== view.beds_requested)
          body.beds_requested = beds;
      }
      if (editWhen) {
        const when = new Date(editWhen).toISOString();
        if (when !== view.triggered_at) body.triggered_at = when;
      }
      const updated = await api.planblanc.update(view.id, body);
      setActivations((prev) => prev.map((a) => (a.id === updated.id ? updated : a)));
      setActivation((prev) => (prev && prev.id === updated.id ? updated : prev));
      setEditing(false);
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function trigger(): Promise<boolean> {
    setBusy(true);
    try {
      const res = await api.planblanc.activate({
        reason,
        beds_requested: parseInt(createBeds, 10),
        commander_name: createCommander.trim() || undefined,
        triggered_at: createSince ? new Date(createSince).toISOString() : undefined,
        open: openBody(),
      });
      setActivation(res.activation);
      // The card follows the birth: a plan the operator just created is the
      // one they came to look at, even if they were reading an old one.
      setViewId(res.activation.id);
      setOpenReport(res.report);
      setLiftReport(null);
      setReason('');
      setCreateBeds('');
      setCreateCommander('');
      setCreateSince('');
      setPicks({});
      setError(null);
      setBedTick((x) => x + 1);
      await load();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function addBeds() {
    if (!activation) return;
    setBusy(true);
    try {
      const res = await api.planblanc.openBeds(activation.id, openBody());
      setOpenReport(res);
      setLiftReport(null);
      setPicks({});
      setError(null);
      setBedTick((x) => x + 1);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function lift(): Promise<boolean> {
    if (!activation) return false;
    setBusy(true);
    try {
      const rep = await api.planblanc.lift(activation.id, liftReason);
      // The lift report is the part that must not scroll away: it names the
      // beds that could not be closed and the capacities that could not be
      // put back. Surfaced here, and again on the capacity screen.
      setLiftReport(rep);
      setOpenReport(null);
      setActivation(null);
      setLiftReason('');
      setError(null);
      setBedTick((x) => x + 1);
      await load();
      return true;
    } catch (e) {
      setError(String(e));
      return false;
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.trigger.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.pb.trigger.title'),
              subtitle: activation
                ? `${t('pb.status.active')} · ${activation.trigger_reason}`
                : t('pb.status.none'),
              tables: [
                {
                  columns: [
                    t('pb.trigger.room'),
                    t('common.unit'),
                    t('pb.trigger.capacity'),
                    t('pb.trigger.bedRows'),
                    t('pb.trigger.headroom'),
                    t('pb.trigger.ceiling'),
                    t('pb.trigger.asked'),
                  ],
                  rows: rooms.map((r) => {
                    const p = requested.find((x) => x.room_id === r.room_id);
                    return [
                      r.room_label,
                      r.unit_name,
                      String(r.capacity),
                      String(r.bed_rows),
                      String(r.headroom),
                      String(r.headroom + r.convertible),
                      p
                        ? String(p.bedsTotal) +
                          (p.transform > 0
                            ? ` (${t('pb.trigger.transformedN', { count: p.transform })})`
                            : '') +
                          (p.convert ? ` (${t('pb.trigger.convert')})` : '')
                        : '—',
                    ];
                  }),
                },
              ],
              notes: reason || undefined,
              signature: t('pb.trigger.signature'),
            })}
          />
        </div>
      </div>

      {error && <p className="error-text">{error}</p>}

      {view ? (
        <div className="card pb-active">
          {/* One line saying one thing: the title names the object, the badge
              carries the state of the plan being read, and the select — the
              only place a plan is spelled out — switches between them. An
              earlier revision named the same plan twice on the same line. */}
          <div className="controls pb-plan-bar">
            <div className="controls pb-plan-heading">
              <h2>{t('module.planBlanc')}</h2>
              <span className={`pb-plan-status ${view.status}`}>
                <span className="pb-plan-dot" aria-hidden="true" />
                {view.status === 'active'
                  ? t('pb.trigger.badgeRunning')
                  : t('pb.trigger.badgeLifted')}
              </span>
            </div>
            <div className="controls">
              <select
                id="pb-plan-pick"
                className="pb-plan-pick"
                aria-label={t('pb.trigger.pickPlan')}
                value={view.id}
                onChange={(e) => {
                  setViewId(e.target.value);
                  setEditing(false);
                }}
              >
                {activations.map((a) => (
                  <option key={a.id} value={a.id}>
                    {a.status === 'active' ? '● ' : ''}
                    {printStamp(a.triggered_at)} · {a.trigger_reason}
                  </option>
                ))}
              </select>
              <button
                className="ghost"
                disabled={view.status !== 'active' || !command || busy}
                title={
                  view.status !== 'active' ? t('pb.trigger.editLifted') : undefined
                }
                onClick={() => (editing ? setEditing(false) : startEdit())}
              >
                {editing ? t('pb.trigger.editCancel') : t('pb.trigger.edit')}
              </button>
              <button
                className="ghost pb-new-plan"
                disabled={busy || !command}
                title={activation ? t('pb.trigger.newPlanBlocked') : undefined}
                onClick={newPlan}
              >
                ＋ {t('pb.trigger.newPlan')}
              </button>
            </div>
          </div>
          <dl className="pb-facts">
            <div>
              <dt>{t('pb.trigger.reason')}</dt>
              {editing ? (
                <dd>
                  <textarea
                    value={editReason}
                    onChange={(e) => setEditReason(e.target.value)}
                    rows={2}
                  />
                </dd>
              ) : (
                <dd>{view.trigger_reason}</dd>
              )}
            </div>
            <div>
              <dt>{t('pb.trigger.commander')}</dt>
              {editing ? (
                <dd>
                  <input
                    type="text"
                    value={editCommander}
                    maxLength={120}
                    placeholder={view.triggered_by_name ?? undefined}
                    onChange={(e) => setEditCommander(e.target.value)}
                  />
                </dd>
              ) : (
                <dd>{view.commander_name ?? view.triggered_by_name ?? '—'}</dd>
              )}
            </div>
            <div>
              <dt>{t('pb.trigger.since')}</dt>
              {editing ? (
                <dd>
                  <input
                    type="datetime-local"
                    value={editWhen}
                    onChange={(e) => setEditWhen(e.target.value)}
                  />
                </dd>
              ) : (
                <dd>{printStamp(view.triggered_at)}</dd>
              )}
            </div>
            {/* The number the plan was opened for, stated at the trigger and
                revisable like every other stated fact — the estimate made at
                the PC is corrected as the situation unfolds. Shown while
                editing even when it was never stated, so the blank can be
                filled in. */}
            {(view.beds_requested !== null || editing) && (
              <div>
                <dt>{t('pb.trigger.bedsAskedLabel')}</dt>
                {editing ? (
                  <dd>
                    <input
                      type="number"
                      min={0}
                      value={editBeds}
                      onChange={(e) => setEditBeds(e.target.value)}
                    />
                  </dd>
                ) : (
                  <dd>{t('pb.trigger.bedsN', { count: view.beds_requested ?? 0 })}</dd>
                )}
              </div>
            )}
            {/* Triggerer and commander are the same person until the plan
                hands over command — repeating the same name twice reads as
                duplicated data, so the line is compared against what the
                commander field actually shows, fallback included. */}
            {view.triggered_by_name &&
              view.triggered_by_name !== (view.commander_name ?? view.triggered_by_name) && (
                <div>
                  <dt>{t('pb.trigger.by')}</dt>
                  <dd>{view.triggered_by_name}</dd>
                </div>
              )}
            {view.status === 'lifted' && view.lifted_at && (
              <div>
                <dt>{t('pb.lift.title')}</dt>
                <dd>
                  {printStamp(view.lifted_at)}
                  {view.lifted_by_name ? ` · ${view.lifted_by_name}` : ''}
                  {view.lift_reason ? ` — ${view.lift_reason}` : ''}
                </dd>
              </div>
            )}
            {surgeBeds.length > 0 && (
              <div>
                <dt>{t('pb.trigger.planBeds')}</dt>
                <dd>
                  <p className="pb-bedsum">
                    {t('pb.trigger.bedSummary', {
                      total: surgeBeds.length,
                      used: surgeUsed,
                      free: surgeBeds.length - surgeUsed,
                    })}
                  </p>
                  <ul className="pb-plan-rooms">
                    {planRooms.map((r, i) => (
                      <li key={i}>
                        {r.room}
                        {r.unit ? ` · ${r.unit}` : ''} ·{' '}
                        {t('pb.trigger.bedsN', { count: r.count })}
                        {r.converted ? ` (${t('pb.trigger.convert')})` : ''}
                      </li>
                    ))}
                  </ul>
                </dd>
              </div>
            )}
          </dl>
          {editing && (
            <div className="controls pb-edit-bar">
              <button className="primary" disabled={busy} onClick={() => void saveEdit()}>
                {t('pb.trigger.editSave')}
              </button>
              <button className="ghost" disabled={busy} onClick={() => setEditing(false)}>
                {t('pb.trigger.editCancel')}
              </button>
            </div>
          )}
        </div>
      ) : (
        <div className="card">
          <h2>{t('pb.trigger.howItWorks')}</h2>
          <p>{t('pb.trigger.howItWorksText')}</p>
          <button className="primary" disabled={!command || busy} onClick={newPlan}>
            {t('pb.trigger.newPlan')}
          </button>
        </div>
      )}

      {/* The page opens on the plan itself; the scope now sits inside the
          room card, directly above the list it filters and pre-arms. */}

      <div className="card">
        <h2>{activation ? t('pb.trigger.openMore') : t('pb.trigger.plan')}</h2>
        {/* The plan's facts are written in one place: the "Nouveau plan
            blanc" dialog. The sheet below is the bed list it feeds —
            ticks made here are the beds the new plan opens on its first
            second, or the beds added to the one running. */}
        {!activation && command && (
          <p className="pb-hint">
            {t('pb.trigger.newPlanIntro')}{' '}
            <button className="linklike" onClick={newPlan}>
              ＋ {t('pb.trigger.newPlan')}
            </button>
          </p>
        )}

        {/* The scope sits directly above the list: what it filters and what
            it pre-arms are on screen together. */}
        <FilterBar onRefresh={() => void load()} busy={busy}>
          <ScopePicker boot={boot} value={scope} onChange={setScope} id="pb-scope" />
        </FilterBar>

        <div className="pb-tabs" role="tablist">
          <button
            role="tab"
            aria-selected={tab === 'available'}
            className={`pb-tab${tab === 'available' ? ' on' : ''}`}
            onClick={() => setTab('available')}
          >
            {t('pb.trigger.tabAvailable')} <span className="pb-tab-n">{rooms.length}</span>
          </button>
          <button
            role="tab"
            aria-selected={tab === 'selected'}
            className={`pb-tab${tab === 'selected' ? ' on' : ''}`}
            onClick={() => setTab('selected')}
          >
            {t('pb.trigger.tabSelected')} <span className="pb-tab-n">{Object.keys(picks).length}</span>
          </button>
          {tab === 'selected' && Object.keys(picks).length > 0 && (
            <button className="ghost" disabled={busy || !command} onClick={() => setPicks({})}>
              {t('pb.trigger.removeAll')}
            </button>
          )}
        </div>

        {tab === 'available' && (
          <>
            {/* Rows stay where they are when ticked — the tick is a state,
                not a move. A list that reflows under the finger while the
                operator ticks wards down is unusable; the selected sheet is
                where picks are read, tuned and removed. */}
            <div className="pb-sheet">
            <table className="pb-supply">
              <thead>
                <tr>
                  <th>
                    <input
                      type="checkbox"
                      aria-label={t('pb.trigger.selectAll')}
                      checked={rooms.length > 0 && Object.keys(picks).length === rooms.length}
                      disabled={busy || !command}
                      onChange={(e) => {
                        if (e.target.checked) {
                          setPicks((prev) => {
                            const next = { ...prev };
                            for (const r of rooms) {
                              if (!next[r.room_id]) next[r.room_id] = defaultPick(r);
                            }
                            return next;
                          });
                        } else {
                          setPicks({});
                        }
                      }}
                    />
                  </th>
                  <th>{t('pb.trigger.room')}</th>
                  <th>{t('common.unit')}</th>
                  <th>{t('pb.trigger.capacity')}</th>
                  <th>{t('pb.trigger.headroom')}</th>
                  <th>{t('pb.trigger.ceiling')}</th>
                  <th>{t('pb.trigger.bedsToTransform')}</th>
                  <th>{t('pb.trigger.bedsToOpen')}</th>
                </tr>
              </thead>
              <tbody>
                {rooms.map((r) => (
                  <tr key={r.room_id} className={picks[r.room_id] ? 'pb-picked' : undefined}>
                    <td>
                      <input
                        type="checkbox"
                        checked={!!picks[r.room_id]}
                        disabled={busy || !command}
                        onChange={(e) =>
                          e.target.checked ? setPick(r.room_id, defaultPick(r)) : dropPick(r.room_id)
                        }
                        aria-label={`${t('pb.trigger.add')} ${r.room_label}`}
                      />
                    </td>
                    <td>
                      {r.room_label}
                      {planRoomIds.has(`${r.room_label}|${r.unit_name}`) && (
                        <span className="pb-badge">{t('pb.trigger.inPlan')}</span>
                      )}
                    </td>
                    <td>{r.unit_name}</td>
                    <td>{r.capacity}</td>
                    <td>{r.headroom}</td>
                    <td>{r.headroom + r.convertible}</td>
                    <td>
                      {r.reactivables.length > 0 ? r.reactivables.length : '—'}
                    </td>
                    <td>
                      {r.headroom > 0 ? r.headroom : r.reactivables.length > 0 ? 0 : 1}
                      {r.headroom === 0 && r.reactivables.length === 0 && r.convertible > 0 && (
                        <span className="pb-hint"> {t('pb.trigger.converts')}</span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            </div>
            {rooms.length === 0 && (
              <p className="pb-hint">{t('pb.trigger.emptyAvailable')}</p>
            )}
          </>
        )}

        {tab === 'selected' && (
          <>
            <div className="pb-sheet">
            {activation && (view?.id ?? '') === activation.id && planGroups.length > 0 && (
              <table className="pb-supply">
                <thead>
                  <tr>
                    <th>{t('pb.trigger.room')}</th>
                    <th>{t('common.unit')}</th>
                    <th>{t('pb.trigger.planBeds')}</th>
                    <th></th>
                  </tr>
                </thead>
                <tbody>
                  {planGroups.map((g) => (
                    <tr key={`${g.room}|${g.unit}`}>
                      <td>
                        {g.room}
                        <span className="pb-badge">{t('pb.trigger.inPlan')}</span>
                      </td>
                      <td>{g.unit}</td>
                      <td>{t('pb.trigger.bedsN', { count: g.beds.length })}</td>
                      <td>
                        <button
                          className="ghost danger"
                          disabled={busy || !command || g.locked}
                          title={g.locked ? t('pb.trigger.patientHere', { room: g.room }) : undefined}
                          onClick={() => void removePlanRoom(g)}
                        >
                          {t('pb.trigger.remove')}
                        </button>
                        {g.locked && (
                          <span className="pb-hint warn">
                            {t('pb.trigger.patientHere', { room: g.room })}
                          </span>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
            {Object.keys(picks).length > 0 && (
              <table className="pb-supply">
                <thead>
                  <tr>
                    <th>{t('pb.trigger.room')}</th>
                    <th>{t('common.unit')}</th>
                    <th>{t('pb.trigger.headroom')}</th>
                    <th>{t('pb.trigger.ceiling')}</th>
                    <th>{t('pb.trigger.bedsToTransform')}</th>
                    <th>{t('pb.trigger.bedsToOpen')}</th>
                    <th></th>
                  </tr>
                </thead>
                <tbody>
                  {rooms
                    .filter((r) => picks[r.room_id])
                    .map((r) => {
                      const p = pickFor(r.room_id);
                      const n = parseInt(p.beds, 10);
                      const overLimit = Number.isFinite(n) && n > r.headroom + r.convertible;
                      const converts = Number.isFinite(n) && n > r.headroom;
                      return (
                        <tr key={r.room_id} className={overLimit ? 'pb-over' : undefined}>
                          <td>{r.room_label}</td>
                          <td>{r.unit_name}</td>
                          <td>{r.headroom}</td>
                          <td>{r.headroom + r.convertible}</td>
                          <td>
                            {r.reactivables.length > 0 ? (
                              <input
                                type="number"
                                min={0}
                                max={r.reactivables.length}
                                value={p.transform}
                                disabled={busy || !command}
                                onChange={(e) => {
                                  const v = e.target.value;
                                  if (
                                    (v === '' || parseInt(v, 10) <= 0) &&
                                    (parseInt(p.beds, 10) || 0) <= 0
                                  )
                                    dropPick(r.room_id);
                                  else setPick(r.room_id, { transform: v });
                                }}
                                aria-label={`${t('pb.trigger.bedsToTransform')} ${r.room_label}`}
                              />
                            ) : (
                              '—'
                            )}
                          </td>
                          <td>
                            <input
                              type="number"
                              min={0}
                              max={r.headroom + r.convertible}
                              value={p.beds}
                              disabled={busy || !command}
                              onChange={(e) => {
                                const v = e.target.value;
                                if (
                                  (v === '' || parseInt(v, 10) <= 0) &&
                                  (parseInt(p.transform, 10) || 0) <= 0
                                )
                                  dropPick(r.room_id);
                                else setPick(r.room_id, { beds: v });
                              }}
                              aria-label={`${t('pb.trigger.bedsToOpen')} ${r.room_label}`}
                            />
                            {converts && !overLimit && (
                              <span className="pb-hint">{t('pb.trigger.converts')}</span>
                            )}
                            {overLimit && (
                              <span className="pb-hint warn">
                                {t('pb.trigger.overLimit', {
                                  room: r.room_label,
                                  max: r.headroom + r.convertible,
                                })}
                              </span>
                            )}
                          </td>
                          <td>
                            <button
                              className="ghost"
                              disabled={busy || !command}
                              onClick={() => dropPick(r.room_id)}
                              aria-label={`${t('pb.trigger.remove')} ${r.room_label}`}
                            >
                              ✕ {t('pb.trigger.remove')}
                            </button>
                          </td>
                        </tr>
                      );
                    })}
                </tbody>
              </table>
            )}
            </div>
            {Object.keys(picks).length === 0 &&
              !(activation && (view?.id ?? '') === activation.id && planGroups.length > 0) && (
                <p className="pb-hint">{t('pb.trigger.emptySelected')}</p>
              )}
          </>
        )}

        {requested.length > 0 && (
          <p className="pb-selection">
            {t('pb.trigger.selectionSummary', {
              beds: totalAsked,
              rooms: requested.length,
            })}{' '}
            —{' '}
            {requested
              .map((r) => {
                const parts: string[] = [];
                if (r.transform > 0)
                  parts.push(t('pb.trigger.transformedN', { count: r.transform }));
                if (r.beds > 0)
                  parts.push(
                    t('pb.trigger.addedN', { count: r.beds }) +
                      (r.convert ? ` (${t('pb.trigger.convert')})` : ''),
                  );
                return `${r.room_label} : ${parts.join(' + ')}`;
              })
              .join(' · ')}
          </p>
        )}

        <div className="controls" style={{ marginTop: '0.6rem' }}>
          {activation ? (
            <button
              className="primary"
              disabled={busy || !command || totalAsked === 0}
              title={
                !command
                  ? t('pb.trigger.needCrisisManager', {
                      role: module?.granted_role ?? t('pb.trigger.none'),
                    })
                  : undefined
              }
              onClick={() => void addBeds()}
            >
              {totalAsked > 0
                ? t('pb.trigger.openBeds', { count: totalAsked })
                : t('pb.trigger.pickBedsFirst')}
            </button>
          ) : (
            <button
              className="primary"
              disabled={busy || !command}
              title={
                !command
                  ? t('pb.trigger.needCrisisManager', {
                      role: module?.granted_role ?? t('pb.trigger.none'),
                    })
                  : undefined
              }
              onClick={newPlan}
            >
              ＋ {t('pb.trigger.newPlan')}
            </button>
          )}
          {command && activation && totalAsked === 0 && (
            <span className="pb-hint">{t('pb.trigger.pickBedsFirst')}</span>
          )}
          {command && blocking.length > 0 && (
            <span className="pb-hint warn">{t('pb.trigger.blockingHint')}</span>
          )}
          {!command && (
            <span className="pb-hint">
              {t('pb.trigger.readOnly', {
                role: module?.granted_role ?? t('pb.trigger.none'),
              })}
            </span>
          )}
        </div>
      </div>

      <SummaryStrip
        stats={[
          {
            value: activation ? activation.beds_live : 0,
            label: t('pb.trigger.liveSurge'),
          },
          {
            value: scoped.headroom,
            label: t('pb.trigger.headroom'),
          },
          {
            value: scoped.convertibleRooms,
            label: t('pb.trigger.convertibleRooms'),
            tone: 'warn',
          },
          {
            value: scoped.reactivatable,
            label: t('pb.trigger.reactivatable'),
          },
          {
            value: totalAsked,
            label: t('pb.trigger.asked'),
            hideWhenZero: true,
          },
        ]}
      />

      {openReport && (openReport.opened.length > 0 || openReport.refused.length > 0) && (
        <div className="card pb-report">
          <h2>{t('pb.trigger.report')}</h2>
          <p className="ok-text">
            {t('pb.trigger.openedN', { count: openReport.opened.length })} ·{' '}
            {t('pb.trigger.reactivatedN', { count: openReport.reactivated.length })} ·{' '}
            {t('pb.trigger.expandedN', { count: openReport.expanded.length })}
          </p>
          {openReport.refused.length > 0 && (
            <ul className="pb-refused">
              {openReport.refused.map((r, i) => (
                <li key={i}>{r}</li>
              ))}
            </ul>
          )}
        </div>
      )}

      {liftReport && (
        <div className="card pb-report">
          <h2>{t('pb.lift.report')}</h2>
          <p className="ok-text">
            {t('pb.lift.removed', { count: liftReport.removed })} ·{' '}
            {t('pb.lift.retired', { count: liftReport.retired })} ·{' '}
            {t('pb.lift.restored', { count: liftReport.restored })} ·{' '}
            {t('pb.lift.left', { count: liftReport.left })}
          </p>
          {liftReport.held > 0 && (
            <p className="error-text">
              {t('pb.lift.held', { count: liftReport.held })}
              {' — '}
              {liftReport.held_detail.join(' ')}
            </p>
          )}
          {liftReport.capacity_blocked.length > 0 && (
            <p className="error-text">{liftReport.capacity_blocked.join(' ')}</p>
          )}
          <p className="pb-hint">{t('pb.trigger.afterLift')}</p>
        </div>
      )}


      {activation && (
        <div className="card">
          <h2>{t('pb.lift.title')}</h2>
          <div className="filter-group">
            <label htmlFor="pb-lift-reason">{t('pb.lift.reasonLabel')}</label>
            <textarea
              id="pb-lift-reason"
              rows={2}
              value={liftReason}
              disabled={busy || !command}
              onChange={(e) => setLiftReason(e.target.value)}
            />
          </div>
          <button
            className="ghost danger"
            disabled={busy || !command || liftReason.trim() === ''}
            onClick={() => void lift()}
          >
            {t('pb.lift.button')}
          </button>
          {blocking.length > 0 && (
            <p className="pb-hint">{t('pb.trigger.blockingHint')}</p>
          )}
        </div>
      )}

      {/* "Nouveau plan blanc" is a form, not a scroll. One dialog holds the
          whole creation act: when a plan is still running it asks for the
          lift first — the server allows exactly one plan — and the moment
          the lift lands the same dialog becomes the birth certificate:
          motif, commander, number of beds, start. */}
      {newOpen && (
        <div
          className="pb-modal-scrim"
          onClick={(e) => {
            if (e.target === e.currentTarget) setNewOpen(false);
          }}
        >
          <div className="pb-modal" role="dialog" aria-modal="true" aria-labelledby="pb-new-title">
            <div className="controls pb-modal-head">
              <h2 id="pb-new-title">{t('pb.trigger.newPlan')}</h2>
              <button
                className="ghost"
                aria-label={t('pb.trigger.editCancel')}
                onClick={() => setNewOpen(false)}
              >
                ✕
              </button>
            </div>
            {error && <p className="error-text">{error}</p>}
            {activation ? (
              <>
                <p className="pb-hint">{t('pb.trigger.newPlanBlocked')}</p>
                <div className="filter-group">
                  <label htmlFor="pb-modal-lift">{t('pb.lift.reasonLabel')}</label>
                  <textarea
                    id="pb-modal-lift"
                    rows={2}
                    autoFocus
                    value={liftReason}
                    disabled={busy || !command}
                    onChange={(e) => setLiftReason(e.target.value)}
                  />
                </div>
                <div className="controls">
                  <button
                    className="primary"
                    disabled={busy || !command || liftReason.trim() === ''}
                    onClick={() => void lift()}
                  >
                    {t('pb.lift.button')}
                  </button>
                  <button className="ghost" disabled={busy} onClick={() => setNewOpen(false)}>
                    {t('pb.trigger.editCancel')}
                  </button>
                </div>
              </>
            ) : (
              <>
                <div className="filter-group">
                  <label htmlFor="pb-new-reason">{t('pb.trigger.reasonLabel')}</label>
                  <textarea
                    id="pb-new-reason"
                    rows={2}
                    autoFocus
                    value={reason}
                    disabled={busy || !command}
                    onChange={(e) => setReason(e.target.value)}
                    placeholder={t('pb.trigger.reasonPlaceholder')}
                  />
                </div>
                <div className="controls pb-modal-grid">
                  <div className="filter-group">
                    <label htmlFor="pb-new-beds">{t('pb.trigger.bedsAskedLabel')}</label>
                    <input
                      id="pb-new-beds"
                      type="number"
                      min={0}
                      value={createBeds}
                      disabled={busy || !command}
                      onChange={(e) => setCreateBeds(e.target.value)}
                    />
                  </div>
                  <div className="filter-group">
                    <label htmlFor="pb-new-commander">{t('pb.trigger.commander')}</label>
                    <input
                      id="pb-new-commander"
                      type="text"
                      maxLength={120}
                      value={createCommander}
                      disabled={busy || !command}
                      onChange={(e) => setCreateCommander(e.target.value)}
                    />
                  </div>
                  <div className="filter-group">
                    <label htmlFor="pb-new-since">{t('pb.trigger.since')}</label>
                    <input
                      id="pb-new-since"
                      type="datetime-local"
                      value={createSince}
                      disabled={busy || !command}
                      onChange={(e) => setCreateSince(e.target.value)}
                    />
                  </div>
                </div>
                {requested.length > 0 ? (
                  <p className="pb-selection">
                    {t('pb.trigger.selectionSummary', {
                      beds: totalAsked,
                      rooms: requested.length,
                    })}
                  </p>
                ) : (
                  <p className="pb-hint">{t('pb.trigger.newPlanBedsHint')}</p>
                )}
                <div className="controls">
                  <button
                    className="primary"
                    disabled={
                      busy ||
                      !command ||
                      reason.trim() === '' ||
                      bedsMissing ||
                      bedsMismatch ||
                      startInFuture
                    }
                    title={
                      !command
                        ? t('pb.trigger.needCrisisManager', {
                            role: module?.granted_role ?? t('pb.trigger.none'),
                          })
                        : undefined
                    }
                    onClick={() => {
                      void (async () => {
                        if (await trigger()) setNewOpen(false);
                      })();
                    }}
                  >
                    {totalAsked > 0
                      ? // The beds ticked are part of the plan from its first
                        // second: the label says so, the activation opens them.
                        t('pb.trigger.activate', { count: totalAsked })
                      : t('pb.trigger.activateNoBeds')}
                  </button>
                  <button className="ghost" disabled={busy} onClick={() => setNewOpen(false)}>
                    {t('pb.trigger.editCancel')}
                  </button>
                </div>
                {command && reason.trim() === '' && (
                  <p className="pb-hint">{t('pb.trigger.reasonFirst')}</p>
                )}
                {command && reason.trim() !== '' && bedsMismatch && (
                  <p className="pb-hint warn">
                    {t('pb.trigger.bedsAskedMismatch', { beds: totalAsked })}
                  </p>
                )}
                {command && startInFuture && (
                  <p className="pb-hint warn">{t('pb.trigger.startFuture')}</p>
                )}
              </>
            )}
          </div>
        </div>
      )}
    </>
  );
}
