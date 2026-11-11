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
import { useCallback, useEffect, useMemo, useState } from 'react';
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
  beds: string;
  convert: boolean;
}

export function PbTriggerPage({ boot, user, module }: Props) {
  const { t } = useTranslation();
  const [activation, setActivation] = useState<PbActivation | null>(null);
  const [supply, setSupply] = useState<PbSupply | null>(null);
  const [scope, setScope] = useState('');
  const [reason, setReason] = useState('');
  const [liftReason, setLiftReason] = useState('');
  const [picks, setPicks] = useState<Record<string, RoomPick>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Two reports, not one union. An open report and a lift report answer
  // different questions and are read at different moments; holding both in
  // one slot means narrowing it at every read and losing the fields the
  // narrowing cannot see.
  const [openReport, setOpenReport] = useState<PbOpenReport | null>(null);
  const [liftReport, setLiftReport] = useState<PbLiftReport | null>(null);

  const command = canCommand(user, module);

  // The whole hospital is fetched and the scope is applied here rather than
  // sent as a query. The scope control selects a building or a pole as
  // readily as a unit, and a server that only understands units would
  // quietly ignore the other two — which reads as "this building has no
  // surge capacity" rather than "I did not understand the question".
  const load = useCallback(async () => {
    try {
      const [a, s] = await Promise.all([api.planblanc.current(), api.planblanc.supply()]);
      setActivation(a);
      setSupply(s);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['bed.']), () => void load());

  const rooms = useMemo(() => {
    const all = supply?.rooms ?? [];
    const ids = new Set(scopeUnitIds(scope, boot));
    return all.filter((r) => ids.has(r.unit_id));
  }, [supply, scope, boot]);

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

  const pickFor = (roomId: string): RoomPick => picks[roomId] ?? { beds: '', convert: false };

  const setPick = (roomId: string, patch: Partial<RoomPick>) =>
    setPicks((p) => ({ ...p, [roomId]: { ...pickFor(roomId), ...patch } }));

  /** The rooms actually asked for, with what each one costs. */
  const requested = useMemo(() => {
    const out: {
      room_id: string;
      room_label: string;
      beds: number;
      headroom: number;
      convert: boolean;
      needsConvert: boolean;
      overLimit: boolean;
    }[] = [];
    for (const r of rooms) {
      const p = pickFor(r.room_id);
      const n = parseInt(p.beds, 10);
      if (!Number.isFinite(n) || n <= 0) continue;
      out.push({
        room_id: r.room_id,
        room_label: r.room_label,
        beds: n,
        headroom: r.headroom,
        convert: p.convert,
        needsConvert: n > r.headroom,
        overLimit: n > r.headroom + r.convertible,
      });
    }
    return out;
  }, [rooms, picks]);

  const blocking = requested.filter((r) => (r.needsConvert && !r.convert) || r.overLimit);
  const totalAsked = requested.reduce((a, r) => a + r.beds, 0);

  function openBody() {
    return {
      rooms: requested
        .filter((r) => !r.overLimit && (!r.needsConvert || r.convert))
        .map((r) => ({ room_id: r.room_id, beds: r.beds, convert: r.convert })),
    };
  }

  async function trigger() {
    setBusy(true);
    try {
      const res = await api.planblanc.activate({ reason, open: openBody() });
      setActivation(res.activation);
      setOpenReport(res.report);
      setLiftReport(null);
      setReason('');
      setPicks({});
      setError(null);
      await load();
    } catch (e) {
      setError(String(e));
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
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function lift() {
    if (!activation) return;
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
      await load();
    } catch (e) {
      setError(String(e));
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
                      p ? String(p.beds) + (p.convert ? ` (${t('pb.trigger.convert')})` : '') : '—',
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

      <FilterBar onRefresh={() => void load()} busy={busy}>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="pb-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      {activation ? (
        <div className="card pb-active">
          <h2>{t('pb.trigger.running')}</h2>
          <dl className="pb-facts">
            <div>
              <dt>{t('pb.trigger.reason')}</dt>
              <dd>{activation.trigger_reason}</dd>
            </div>
            <div>
              <dt>{t('pb.trigger.by')}</dt>
              <dd>{activation.triggered_by_name ?? '—'}</dd>
            </div>
            <div>
              <dt>{t('pb.trigger.since')}</dt>
              <dd>{printStamp(activation.triggered_at)}</dd>
            </div>
          </dl>
        </div>
      ) : null}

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
        </div>
      )}

      <div className="card">
        <h2>{activation ? t('pb.trigger.openMore') : t('pb.trigger.plan')}</h2>
        <div className="filter-group">
          <label htmlFor="pb-reason">{t('pb.trigger.reasonLabel')}</label>
          <textarea
            id="pb-reason"
            rows={2}
            value={reason}
            disabled={!!activation || busy || !command}
            onChange={(e) => setReason(e.target.value)}
            placeholder={t('pb.trigger.reasonPlaceholder')}
          />
        </div>

        <table className="pb-supply">
          <thead>
            <tr>
              <th>{t('pb.trigger.room')}</th>
              <th>{t('common.unit')}</th>
              <th>{t('pb.trigger.capacity')}</th>
              <th>{t('pb.trigger.headroom')}</th>
              <th>{t('pb.trigger.ceiling')}</th>
              <th>{t('pb.trigger.bedsToOpen')}</th>
              <th>{t('pb.trigger.convert')}</th>
            </tr>
          </thead>
          <tbody>
            {rooms.map((r) => {
              const p = pickFor(r.room_id);
              const n = parseInt(p.beds, 10);
              const needsConvert = Number.isFinite(n) && n > r.headroom;
              const overLimit = Number.isFinite(n) && n > r.headroom + r.convertible;
              return (
                <tr key={r.room_id} className={overLimit ? 'pb-over' : undefined}>
                  <td>{r.room_label}</td>
                  <td>{r.unit_name}</td>
                  <td>{r.capacity}</td>
                  <td>{r.headroom}</td>
                  <td>{r.headroom + r.convertible}</td>
                  <td>
                    <input
                      type="number"
                      min={0}
                      max={r.headroom + r.convertible}
                      value={p.beds}
                      disabled={busy || !command}
                      onChange={(e) => setPick(r.room_id, { beds: e.target.value })}
                      aria-label={`${t('pb.trigger.bedsToOpen')} ${r.room_label}`}
                    />
                  </td>
                  <td>
                    <input
                      type="checkbox"
                      checked={p.convert}
                      disabled={busy || !command || r.convertible === 0}
                      onChange={(e) => setPick(r.room_id, { convert: e.target.checked })}
                      aria-label={`${t('pb.trigger.convert')} ${r.room_label}`}
                    />
                    {needsConvert && !p.convert && (
                      <span className="pb-hint warn">
                        {t('pb.trigger.convertNeeded', { room: r.room_label })}
                      </span>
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
                </tr>
              );
            })}
          </tbody>
        </table>

        <div className="controls" style={{ marginTop: '0.6rem' }}>
          <button
            className="primary"
            disabled={busy || !command || (!activation && reason.trim() === '')}
            title={
              !command
                ? t('pb.trigger.needCrisisManager', {
                    role: module?.granted_role ?? t('pb.trigger.none'),
                  })
                : undefined
            }
            onClick={() => void (activation ? addBeds() : trigger())}
          >
            {activation
              ? t('pb.trigger.openBeds', { count: totalAsked })
              : t('pb.trigger.activate', { count: totalAsked })}
          </button>
          {!command && (
            <span className="pb-hint">
              {t('pb.trigger.readOnly', {
                role: module?.granted_role ?? t('pb.trigger.none'),
              })}
            </span>
          )}
        </div>
      </div>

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
    </>
  );
}
