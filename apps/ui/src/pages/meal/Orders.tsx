/**
 * Ward order screen — the meal sheet a ward fills in for its own patients.
 *
 * The roster is the ward's live stays, not a list of orders. That matters:
 * the question at 07:00 is "who have I not fed yet", and a screen built from
 * the orders table can only ever show people who are already on it.
 *
 * Placing an order is an upsert, so a row can be edited in place — a regime
 * change rewrites the same slot rather than deleting and recreating it. The
 * companion tray is derived from the stay and never asked here, because the
 * ward and the kitchen must not hold separate opinions about who slept in
 * the room.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { MEALS, defaultMeal, hospitalClock } from './shared';
import type { Bootstrap, Cockpit, Meal, MealMenu, MealOrder, StayView } from '../../types';
import { FilterBar } from '../../components/FilterBar';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

interface Draft {
  option_code: string;
  note: string;
}

interface BedLabel {
  bed: string;
  room: string;
  unit: string;
}

/** Mirrors `Companion::present()`: an unnamed overnight flag still counts. */
function companionPresent(s: StayView): boolean {
  return s.companion_overnight || (s.companion_relation ?? '').trim() !== '';
}

function labelIndex(cockpit: Cockpit): Map<string, BedLabel> {
  const out = new Map<string, BedLabel>();
  for (const board of cockpit.boards) {
    for (const room of board.rooms) {
      for (const bed of room.beds) {
        out.set(bed.bed_id, { bed: bed.label, room: room.label, unit: board.name });
      }
    }
  }
  return out;
}

export function MealOrdersPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const [date, setDate] = useState(() => hospitalClock(tz).date);
  const [meal, setMeal] = useState<Meal>(() => defaultMeal(hospitalClock(tz).hour));
  const [stays, setStays] = useState<StayView[]>([]);
  const [orders, setOrders] = useState<MealOrder[]>([]);
  const [menus, setMenus] = useState<MealMenu[]>([]);
  const [beds, setBeds] = useState<Map<string, BedLabel>>(new Map());
  const [drafts, setDrafts] = useState<Record<string, Draft>>({});
  const [unitFilter, setUnitFilter] = useState('');
  const [onlyMissing, setOnlyMissing] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  // Bulk: the ward selects a set of patients and gives them all the same
  // choice in one action, instead of clicking place down the column.
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [bulkOption, setBulkOption] = useState('standard');
  const [bulkBusy, setBulkBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      const [staysAll, dayOrders, dayMenus, cockpit] = await Promise.all([
        // The stays endpoint returns everything visible; "who is here now" is
        // ours to decide, so the active filter happens here.
        api.stays(),
        api.repas.orders({ date, meal }),
        api.repas.menus({ date }),
        api.cockpit(),
      ]);
      setStays(staysAll.filter((s) => s.status === 'active'));
      setOrders(dayOrders);
      setMenus(dayMenus);
      setBeds(labelIndex(cockpit));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [date, meal]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'repas', () => void load(), ['bed.', 'stay.']), () => void load());

  const orderFor = useMemo(() => {
    const m = new Map<string, MealOrder>();
    for (const o of orders) m.set(o.stay_id, o);
    return m;
  }, [orders]);

  const menuFor = useCallback(
    (unitId: string): MealMenu | undefined =>
      menus.find((m) => m.unit_id === unitId && m.meal === meal),
    [menus, meal],
  );

  const units = useMemo(
    () => [...boot.units].sort((a, b) => a.name.localeCompare(b.name)),
    [boot.units],
  );

  const roster = useMemo(() => {
    const rows = stays.filter((s) => !unitFilter || s.unit_id === unitFilter);
    return rows.sort((a, b) => {
      const ua = beds.get(a.bed_id)?.unit ?? '';
      const ub = beds.get(b.bed_id)?.unit ?? '';
      return (
        ua.localeCompare(ub) ||
        (beds.get(a.bed_id)?.room ?? '').localeCompare(beds.get(b.bed_id)?.room ?? '') ||
        (beds.get(a.bed_id)?.bed ?? '').localeCompare(beds.get(b.bed_id)?.bed ?? '')
      );
    });
  }, [stays, beds, unitFilter]);

  const visible = onlyMissing ? roster.filter((s) => !orderFor.get(s.id)) : roster;

  // The menu's own `standard` is the default choice, not a separate empty
  // option. Writing NULL for "no choice" is what made the kitchen show two
  // `standard` lines with the count split between them: the menu's explicit
  // `standard` and the empty selection are the same tray but grouped apart.
  // Defaulting to the real code keeps one bucket.
  function defaultOptionCode(unitId: string): string {
    const menu = menuFor(unitId);
    if (!menu || menu.options.length === 0) return '';
    if (menu.options.some((o) => o.code === 'standard')) return 'standard';
    return menu.options[0].code;
  }

  function draftFor(s: StayView): Draft {
    const d = drafts[s.id];
    if (d) return d;
    const o = orderFor.get(s.id);
    return { option_code: o?.option_code ?? defaultOptionCode(s.unit_id), note: o?.note ?? '' };
  }

  function isDirty(s: StayView): boolean {
    const d = drafts[s.id];
    if (!d) return false;
    const o = orderFor.get(s.id);
    return d.option_code !== (o?.option_code ?? '') || d.note !== (o?.note ?? '');
  }

  async function save(s: StayView) {
    const d = draftFor(s);
    const menu = menuFor(s.unit_id);
    setBusy(s.id);
    try {
      await api.repas.order({
        stay_id: s.id,
        date,
        meal,
        menu_id: menu?.id ?? null,
        option_code: d.option_code || null,
        note: d.note || null,
      });
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function cancel(s: StayView) {
    const o = orderFor.get(s.id);
    if (!o) return;
    setBusy(s.id);
    try {
      await api.repas.setOrderStatus(o.id, 'cancelled');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  function toggleSelected(id: string) {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }

  const allVisibleSelected =
    visible.length > 0 && visible.every((s) => selected.has(s.id));

  function toggleSelectAll() {
    setSelected((prev) => {
      if (visible.every((s) => prev.has(s.id))) {
        const next = new Set(prev);
        for (const s of visible) next.delete(s.id);
        return next;
      }
      const next = new Set(prev);
      for (const s of visible) next.add(s.id);
      return next;
    });
  }

  // The bulk choice list is the union of the options across the selected
  // patients' menus, so a batch spanning units still offers every regime any
  // of them can actually be served.
  const bulkOptions = useMemo(() => {
    const byCode = new Map<string, string>();
    for (const s of visible) {
      if (!selected.has(s.id)) continue;
      for (const opt of menuFor(s.unit_id)?.options ?? []) {
        if (!byCode.has(opt.code)) byCode.set(opt.code, opt.label);
      }
    }
    return [...byCode.entries()].map(([code, label]) => ({ code, label }));
  }, [visible, selected, menuFor]);

  async function bulkApply() {
    if (selected.size === 0) return;
    setBulkBusy(true);
    try {
      const res = await api.repas.ordersBulk({
        stay_ids: [...selected],
        date,
        meal,
        action: 'set',
        option_code: bulkOption || null,
      });
      setNote(t('meal.orders.bulkApplied', { count: res.done }));
      setSelected(new Set());
      setError(null);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBulkBusy(false);
    }
  }

  async function bulkCancel() {
    if (selected.size === 0) return;
    setBulkBusy(true);
    try {
      const res = await api.repas.ordersBulk({
        stay_ids: [...selected],
        date,
        meal,
        action: 'cancel',
      });
      setNote(t('meal.orders.bulkCancelled', { count: res.done }));
      setSelected(new Set());
      setError(null);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBulkBusy(false);
    }
  }

  const ordered = roster.filter((s) => {
    const o = orderFor.get(s.id);
    return o && o.status !== 'cancelled';
  });
  const companionTrays = ordered.filter((s) => companionPresent(s)).length;
  const notOrdered = roster.length - ordered.length;

  return (
    <>
      <div className="page-head">
        <h1>{t('meal.orders.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <div className="filter-group">
          <label htmlFor="ord-date">{t('common.date')}</label>
          <input
            id="ord-date"
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
            aria-label={t('meal.orders.date')}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="ord-meal">{t('meal.menus.meal')}</label>
          <select id="ord-meal" value={meal} onChange={(e) => setMeal(e.target.value as Meal)}>
            {MEALS.map((m) => (
              <option key={m} value={m}>
                {t(`meal.meal.${m}`)}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="ord-unit">{t('common.unit')}</label>
          <select id="ord-unit" value={unitFilter} onChange={(e) => setUnitFilter(e.target.value)}>
            <option value="">{t('meal.orders.allUnits')}</option>
            {units.map((u) => (
              <option key={u.id} value={u.id}>
                {u.name}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="ord-missing">{t('meal.orders.onlyMissing')}</label>
          <span className="filter-check">
            <input
              id="ord-missing"
              type="checkbox"
              checked={onlyMissing}
              onChange={(e) => setOnlyMissing(e.target.checked)}
            />
          </span>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <div className="meal-summary">
        <span className="meal-stat">
          <b>{roster.length}</b> {t('meal.orders.inWard')}
        </span>
        <span className="meal-stat">
          <b>{ordered.length}</b> {t('meal.orders.ordered')}
        </span>
        <span className={`meal-stat${notOrdered > 0 ? ' warn' : ''}`}>
          <b>{notOrdered}</b> {t('meal.orders.notOrdered')}
        </span>
        {companionTrays > 0 && (
          <span className="meal-stat">
            <b>{companionTrays}</b> {t('meal.orders.companionTrays')}
          </span>
        )}
      </div>

      {note && <p className="save-note">{note}</p>}

      {selected.size > 0 && (
        <div className="bulk-bar">
          <span className="bulk-count">
            {t('meal.orders.selectedCount', { count: selected.size })}
          </span>
          <div className="filter-group">
            <label htmlFor="bulk-option">{t('meal.orders.option')}</label>
            <select
              id="bulk-option"
              value={bulkOption}
              onChange={(e) => setBulkOption(e.target.value)}
            >
              {bulkOptions.map((opt) => (
                <option key={opt.code} value={opt.code}>
                  {opt.label}
                </option>
              ))}
            </select>
          </div>
          <button
            className="primary"
            disabled={bulkBusy || bulkOptions.length === 0}
            onClick={() => void bulkApply()}
          >
            {t('meal.orders.bulkApply', { count: selected.size })}
          </button>
          <button className="ghost danger" disabled={bulkBusy} onClick={() => void bulkCancel()}>
            {t('meal.orders.bulkCancel', { count: selected.size })}
          </button>
          <button className="ghost" disabled={bulkBusy} onClick={() => setSelected(new Set())}>
            {t('meal.orders.clearSelection')}
          </button>
        </div>
      )}

      {visible.length === 0 ? (
        <div className="card">
          <div className="empty">{t('meal.orders.empty')}</div>
        </div>
      ) : (
        <div className="card">
          <table className="meal-orders">
            <thead>
              <tr>
                <th className="bulk-col">
                  <input
                    type="checkbox"
                    aria-label={t('meal.orders.selectAll')}
                    checked={allVisibleSelected}
                    onChange={toggleSelectAll}
                  />
                </th>
                <th>{t('meal.orders.patient')}</th>
                <th>{t('meal.orders.where')}</th>
                <th>{t('meal.orders.option')}</th>
                <th>{t('meal.orders.note')}</th>
                <th>{t('meal.orders.status')}</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {visible.map((s) => {
                const o = orderFor.get(s.id);
                const live = o && o.status !== 'cancelled';
                const menu = menuFor(s.unit_id);
                const d = draftFor(s);
                const label = beds.get(s.bed_id);
                return (
                  <tr key={s.id} className={live ? 'ordered' : 'unordered'}>
                    <td className="bulk-col">
                      <input
                        type="checkbox"
                        aria-label={t('meal.orders.selectPatient', { name: s.patient_name })}
                        checked={selected.has(s.id)}
                        onChange={() => toggleSelected(s.id)}
                      />
                    </td>
                    <td>
                      <strong>{s.patient_name}</strong>
                      {companionPresent(s) && (
                        <span className="chip companion" title={t('meal.orders.companionHint')}>
                          <Icon name="family" size={13} /> {t('meal.orders.companionMeal')}
                        </span>
                      )}
                    </td>
                    <td className="muted">
                      {label ? `${label.unit} · ${label.room} · ${label.bed}` : '—'}
                    </td>
                    <td>
                      {menu && menu.options.length > 0 ? (
                        <select
                          value={d.option_code}
                          disabled={busy === s.id}
                          onChange={(e) =>
                            setDrafts((prev) => ({
                              ...prev,
                              [s.id]: { ...draftFor(s), option_code: e.target.value },
                            }))
                          }
                        >
                          {menu.options.map((opt) => (
                            <option key={opt.code} value={opt.code}>
                              {opt.label}
                            </option>
                          ))}
                        </select>
                      ) : (
                        <span className="chip no-menu" title={t('meal.orders.noMenuHint')}>
                          {t('meal.orders.noMenu')}
                        </span>
                      )}
                    </td>
                    <td>
                      <input
                        type="text"
                        value={d.note}
                        placeholder={t('meal.orders.notePlaceholder')}
                        disabled={busy === s.id}
                        onChange={(e) =>
                          setDrafts((prev) => ({
                            ...prev,
                            [s.id]: { ...draftFor(s), note: e.target.value },
                          }))
                        }
                      />
                    </td>
                    <td>
                      {live ? (
                        <span className={`meal-status ${o.status}`}>
                          {t(`meal.orderStatus.${o.status}`)}
                        </span>
                      ) : (
                        <span className="meal-status none">{t('meal.orders.none')}</span>
                      )}
                    </td>
                    <td className="meal-row-actions">
                      <button
                        className="primary"
                        disabled={busy === s.id || !isDirty(s)}
                        onClick={() => void save(s)}
                      >
                        {t(live ? 'meal.orders.update' : 'meal.orders.place')}
                      </button>
                      {live && (
                        <button
                          className="ghost"
                          disabled={busy === s.id}
                          onClick={() => void cancel(s)}
                        >
                          {t('meal.orders.cancelOrder')}
                        </button>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
