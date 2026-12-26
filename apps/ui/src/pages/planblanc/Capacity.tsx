/**
 * Capacité — the surge in the context of the wards it sits on.
 *
 * "Twelve surge beds" is not a useful sentence on its own. Twelve in a
 * 30-bed ward is a hospital coping; twelve in an 18-bed ward is a hospital
 * that has stopped being itself. So every row carries both sides, and the
 * surge states come from the same derivation the cockpit uses — the two
 * screens cannot disagree about what "free" means.
 *
 * The délestage column is a declaration, not a measurement. A ward says
 * what it undertakes to free and what it needs taken; the numbers are never
 * reconciled against actual discharges, because a figure that silently
 * flips depending on someone else's timing is a figure nobody can act on.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import { ScopePicker, unitInScope } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Bootstrap, CurrentUser, ModuleView, PbActivation, PbCapacity, PbOpenedBedRow } from '../../types';
import { canCommand } from './Trigger';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

export function PbCapacityPage({ boot, user, module }: Props) {
  const { t } = useTranslation();
  const [activations, setActivations] = useState<PbActivation[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [data, setData] = useState<PbCapacity | null>(null);
  const [beds, setBeds] = useState<PbOpenedBedRow[]>([]);
  const [scope, setScope] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const command = canCommand(user, module);

  const load = useCallback(async () => {
    try {
      const acts = await api.planblanc.activations(30);
      setActivations(acts);
      // Keep the caller's pick if it is still there; otherwise follow the
      // running crisis, and failing that the most recent one. A screen that
      // reset to "nothing" after a lift would look broken rather than
      // finished.
      setActiveId((cur) => {
        if (cur && acts.some((a) => a.id === cur)) return cur;
        const running = acts.find((a) => a.status === 'active');
        return (running ?? acts[0])?.id ?? '';
      });
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!activeId) {
      setData(null);
      setBeds([]);
      return;
    }
    (async () => {
      try {
        const [c, b] = await Promise.all([
          api.planblanc.capacity(activeId),
          api.planblanc.beds(activeId),
        ]);
        setData(c);
        setBeds(b);
        setError(null);
      } catch (e) {
        setError(String(e));
      }
    })();
  }, [activeId]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['bed.']), () => void load());

  const inScope = useMemo(() => {
    const ok = (unitId: string | null) => unitInScope(scope, unitId, boot);
    return { ok };
  }, [scope, boot]);

  const units = useMemo(() => (data?.units ?? []).filter((u) => inScope.ok(u.unit_id)), [data, inScope]);

  const shownBeds = useMemo(() => beds.filter((b) => inScope.ok(b.unit_id)), [beds, inScope]);

  const totals = useMemo(
    () => ({
      surge: units.reduce((a, u) => a + u.surge_total, 0),
      surgeFree: units.reduce((a, u) => a + u.surge_free, 0),
      surgeOccupied: units.reduce((a, u) => a + u.surge_occupied, 0),
      surgeUnavailable: units.reduce((a, u) => a + u.surge_unavailable, 0),
      surgeGone: units.reduce((a, u) => a + u.surge_gone, 0),
      wardBeds: units.reduce((a, u) => a + u.unit_beds, 0),
      wardFree: units.reduce((a, u) => a + u.unit_free, 0),
    }),
    [units],
  );

  async function closeBed(bed: PbOpenedBedRow) {
    if (!bed.bed_id) return;
    setBusy(true);
    try {
      const res = await api.planblanc.closeBed(activeId, bed.bed_id);
      setNotice(t('pb.capacity.bedClosed', { label: bed.bed_label, as: res.closed_as }));
      const b = await api.planblanc.beds(activeId);
      setBeds(b);
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const [targetUnit, setTargetUnit] = useState('');
  const [freeBeds, setFreeBeds] = useState('0');
  const [takeBeds, setTakeBeds] = useState('0');
  const [targetNote, setTargetNote] = useState('');

  async function declareTarget() {
    if (!targetUnit) return;
    setBusy(true);
    try {
      await api.planblanc.setTarget(activeId, {
        unit_id: targetUnit,
        free_beds: parseInt(freeBeds, 10) || 0,
        take_beds: parseInt(takeBeds, 10) || 0,
        note: targetNote || null,
      });
      const c = await api.planblanc.capacity(activeId);
      setData(c);
      setNotice(t('pb.capacity.targetSaved'));
      setTargetNote('');
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const activation = activations.find((a) => a.id === activeId) ?? null;

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.capacity.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.pb.capacity.title'),
              subtitle: activation
                ? `${t(`pb.status.${activation.status}`)} · ${activation.trigger_reason}`
                : undefined,
              landscape: true,
              tables: [
                {
                  heading: t('pb.capacity.byUnit'),
                  columns: [
                    t('common.unit'),
                    t('pb.capacity.wardBeds'),
                    t('pb.capacity.wardFree'),
                    t('pb.capacity.surgeTotal'),
                    t('pb.capacity.surgeFree'),
                    t('pb.capacity.surgeOccupied'),
                    t('pb.capacity.surgeUnavailable'),
                    t('pb.capacity.targetFree'),
                    t('pb.capacity.targetTake'),
                  ],
                  rows: units.map((u) => [
                    u.unit_name,
                    String(u.unit_beds),
                    String(u.unit_free),
                    String(u.surge_total),
                    String(u.surge_free),
                    String(u.surge_occupied),
                    String(u.surge_unavailable),
                    String(u.target_free),
                    String(u.target_take),
                  ]),
                },
                {
                  heading: t('pb.capacity.expansions'),
                  columns: [
                    t('pb.trigger.room'),
                    t('pb.capacity.previous'),
                    t('pb.capacity.raisedTo'),
                    t('pb.capacity.current'),
                    t('pb.capacity.restored'),
                  ],
                  rows: (data?.expansions ?? []).map((e) => [
                    e.room_label,
                    String(e.previous_capacity),
                    String(e.raised_to),
                    String(e.current_capacity),
                    e.restored ? t('common.yes') : t('common.no'),
                  ]),
                },
              ],
              notes: data ? `${t('pb.capacity.at')} ${printStamp(data.at)}` : undefined,
              signature: t('pb.trigger.signature'),
            })}
          />
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} busy={busy} actions={<ExportButton dataset="pb_beds" />}>
        <div className="filter-group pb-activation-picker">
          <label htmlFor="pb-cap-act">{t('pb.capacity.activation')}</label>
          <select id="pb-cap-act" value={activeId} onChange={(e) => setActiveId(e.target.value)}>
            {activations.length === 0 && <option value="">{t('pb.status.none')}</option>}
            {activations.map((a) => (
              <option key={a.id} value={a.id}>
                {printStamp(a.triggered_at)} · {a.trigger_reason}
              </option>
            ))}
          </select>
        </div>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="pb-cap-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {notice && <p className="ok-text">{notice}</p>}

      {!activeId ? (
        <div className="card">
          <div className="empty">{t('pb.capacity.none')}</div>
        </div>
      ) : (
        <>
          <SummaryStrip
            stats={[
              { value: totals.surge, label: t('pb.capacity.surgeTotal') },
              { value: totals.surgeFree, label: t('pb.capacity.surgeFree') },
              { value: totals.surgeOccupied, label: t('pb.capacity.surgeOccupied') },
              {
                value: totals.surgeUnavailable,
                label: t('pb.capacity.surgeUnavailable'),
                tone: 'warn',
                hideWhenZero: true,
              },
              { value: totals.wardBeds, label: t('pb.capacity.wardBeds') },
              { value: totals.wardFree, label: t('pb.capacity.wardFree') },
              {
                value: totals.surgeGone,
                label: t('pb.capacity.surgeGone'),
                hideWhenZero: true,
              },
            ]}
          />

          <div className="card">
            <h2>{t('pb.capacity.byUnit')}</h2>
            {units.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('common.unit')}</th>
                    <th>{t('pb.capacity.wardBeds')}</th>
                    <th>{t('pb.capacity.wardFree')}</th>
                    <th>{t('pb.capacity.surgeTotal')}</th>
                    <th>{t('pb.capacity.surgeFree')}</th>
                    <th>{t('pb.capacity.surgeOccupied')}</th>
                    <th>{t('pb.capacity.surgeUnavailable')}</th>
                    <th>{t('pb.capacity.targetFree')}</th>
                    <th>{t('pb.capacity.targetTake')}</th>
                  </tr>
                </thead>
                <tbody>
                  {units.map((u) => (
                    <tr key={u.unit_id}>
                      <td>{u.unit_name}</td>
                      <td>{u.unit_beds}</td>
                      <td>{u.unit_free}</td>
                      <td>{u.surge_total}</td>
                      <td>{u.surge_free}</td>
                      <td>{u.surge_occupied}</td>
                      <td className={u.surge_unavailable > 0 ? 'warn-text' : 'muted'}>
                        {u.surge_unavailable}
                      </td>
                      <td className={u.target_free > 0 ? undefined : 'muted'}>{u.target_free}</td>
                      <td className={u.target_take > 0 ? undefined : 'muted'}>{u.target_take}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>

          <div className="card">
            <h2>{t('pb.capacity.delestage')}</h2>
            <p className="muted">{t('pb.capacity.delestageHint')}</p>
            <div className="filter-bar">
              <div className="filter-group">
                <label htmlFor="pb-tgt-unit">{t('common.unit')}</label>
                <select
                  id="pb-tgt-unit"
                  value={targetUnit}
                  disabled={!command}
                  onChange={(e) => setTargetUnit(e.target.value)}
                >
                  <option value="">{t('pb.capacity.pickUnit')}</option>
                  {(boot.units ?? []).map((u) => (
                    <option key={u.id} value={u.id}>
                      {u.name}
                    </option>
                  ))}
                </select>
              </div>
              <div className="filter-group">
                <label htmlFor="pb-tgt-free">{t('pb.capacity.targetFree')}</label>
                <input
                  id="pb-tgt-free"
                  type="number"
                  min={0}
                  value={freeBeds}
                  disabled={!command}
                  onChange={(e) => setFreeBeds(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-tgt-take">{t('pb.capacity.targetTake')}</label>
                <input
                  id="pb-tgt-take"
                  type="number"
                  min={0}
                  value={takeBeds}
                  disabled={!command}
                  onChange={(e) => setTakeBeds(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-tgt-note">{t('common.notes')}</label>
                <input
                  id="pb-tgt-note"
                  type="text"
                  value={targetNote}
                  disabled={!command}
                  onChange={(e) => setTargetNote(e.target.value)}
                />
              </div>
              <button
                className="primary"
                disabled={!command || busy || !targetUnit}
                title={command ? undefined : t('pb.trigger.needCrisisManager')}
                onClick={() => void declareTarget()}
              >
                {t('pb.capacity.declare')}
              </button>
            </div>
          </div>

          <div className="card">
            <h2>{t('pb.capacity.expansions')}</h2>
            <p className="muted">{t('pb.capacity.expansionsHint')}</p>
            {(data?.expansions ?? []).length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('pb.trigger.room')}</th>
                    <th>{t('pb.capacity.previous')}</th>
                    <th>{t('pb.capacity.raisedTo')}</th>
                    <th>{t('pb.capacity.current')}</th>
                    <th>{t('pb.capacity.restored')}</th>
                  </tr>
                </thead>
                <tbody>
                  {(data?.expansions ?? []).map((e) => (
                    <tr key={e.room_id}>
                      <td>{e.room_label}</td>
                      <td>{e.previous_capacity}</td>
                      <td>{e.raised_to}</td>
                      <td>{e.current_capacity}</td>
                      <td>
                        <span className={e.restored ? 'ok-text' : 'warn-text'}>
                          {e.restored ? t('common.yes') : t('common.no')}
                        </span>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>

          <div className="card">
            <h2>{t('pb.capacity.beds')}</h2>
            <p className="muted">{t('pb.capacity.bedsHint')}</p>
            {shownBeds.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('common.bed')}</th>
                    <th>{t('common.unit')}</th>
                    <th>{t('pb.trigger.room')}</th>
                    <th>{t('pb.capacity.source')}</th>
                    <th>{t('common.state')}</th>
                    <th>{t('pb.capacity.closedAs')}</th>
                    <th>{t('common.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {shownBeds.map((b) => (
                    <tr key={b.id}>
                      <td>{b.bed_label}</td>
                      <td>{b.unit_name ?? '—'}</td>
                      <td>{b.room_label ?? '—'}</td>
                      <td>{t(`pb.source.${b.source}`)}</td>
                      <td>{b.state ? t(`pb.state.${b.state}`) : '—'}</td>
                      <td className={b.closed_as ? undefined : 'muted'}>
                        {b.closed_as ? t(`pb.closed.${b.closed_as}`) : t('pb.capacity.stillOpen')}
                      </td>
                      <td className="row-actions">
                        {b.bed_id && !b.closed_at ? (
                          <button
                            className="ghost danger"
                            disabled={busy || !command}
                            onClick={() => void closeBed(b)}
                          >
                            {t('pb.capacity.closeBed')}
                          </button>
                        ) : (
                          <span className="muted">—</span>
                        )}
                      </td>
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
