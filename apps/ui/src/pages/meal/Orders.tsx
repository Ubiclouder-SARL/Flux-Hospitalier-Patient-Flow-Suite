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
import type { Bootstrap, Cockpit, Meal, MealMenu, MealOrder, MenuOption, StayView } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { SummaryStrip } from '../../components/SummaryStrip';
import { ScopePicker, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';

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

  const roster = useMemo(() => {
    const rows = stays.filter((s) => unitInScope(unitFilter, s.unit_id, boot));
    return rows.sort((a, b) => {
      const ua = beds.get(a.bed_id)?.unit ?? '';
      const ub = beds.get(b.bed_id)?.unit ?? '';
      return (
        ua.localeCompare(ub) ||
        (beds.get(a.bed_id)?.room ?? '').localeCompare(beds.get(b.bed_id)?.room ?? '') ||
        (beds.get(a.bed_id)?.bed ?? '').localeCompare(beds.get(b.bed_id)?.bed ?? '')
      );
    });
  }, [stays, beds, unitFilter, boot]);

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

  /**
   * The bulk choice box, as the intersection of what every selected unit
   * actually serves — not the union.
   *
   * The union was the original behaviour, and it is what made the box unsafe:
   * a batch spanning two wards offered a regime only one of them serves, and
   * applying it wrote that regime onto both. Restricting the box to what is
   * common means anything it shows can be applied to every selected row.
   *
   * What gets left out is named rather than silently dropped. "Végétarien is
   * not served in USLD" and "the box is empty and I cannot tell why" are very
   * different things to a coordinator at 19:00, and only the second one looks
   * like a broken screen.
   */
  const bulkChoice = useMemo(() => {
    const none = {
      options: [] as MenuOption[],
      unitsWithoutMenu: [] as string[],
      excluded: [] as { code: string; label: string; missingIn: string[] }[],
    };
    const picked = visible.filter((s) => selected.has(s.id));
    if (picked.length === 0) return none;

    // The intersection is over units, not rows: twenty patients in one ward
    // share one menu and must not weigh twenty times against it.
    const byUnit = new Map<string, { name: string; menu?: MealMenu }>();
    for (const s of picked) {
      if (byUnit.has(s.unit_id)) continue;
      const menu = menuFor(s.unit_id);
      byUnit.set(s.unit_id, {
        name: menu?.unit_name ?? beds.get(s.bed_id)?.unit ?? s.unit_id,
        menu,
      });
    }

    const unitsWithoutMenu = [...byUnit.values()]
      .filter((u) => !u.menu || u.menu.options.length === 0)
      .map((u) => u.name);
    // A unit with no menu offers nothing, and it must not get to vote for a
    // regime either: the server refuses any explicit regime on a ward that has
    // no menu for the meal. Dropping those units before intersecting is what
    // would let the box offer something the button then fails on, so they stay
    // in the set and count as missing every code.
    const entries = [...byUnit.values()];
    const options: MenuOption[] = [];
    const excluded: { code: string; label: string; missingIn: string[] }[] = [];
    const codes = [
      ...new Set(entries.flatMap((u) => (u.menu?.options ?? []).map((o) => o.code))),
    ];

    for (const code of codes) {
      const carriers = entries.filter((u) =>
        (u.menu?.options ?? []).some((o) => o.code === code),
      );
      const missingIn = entries.filter((u) => !carriers.includes(u)).map((u) => u.name);
      // The same code can carry a slightly different label ward to ward. Take
      // the most common one, alphabetically on a tie, so the box is stable
      // rather than depending on which unit the loop happened to reach first.
      const labels = carriers.flatMap((u) =>
        (u.menu?.options ?? []).filter((o) => o.code === code).map((o) => o.label),
      );
      const label = [...new Set(labels)].sort((a, b) => {
        const byCount = labels.filter((l) => l === b).length - labels.filter((l) => l === a).length;
        return byCount !== 0 ? byCount : a.localeCompare(b);
      })[0];
      if (missingIn.length === 0) options.push({ code, label });
      else excluded.push({ code, label, missingIn });
    }

    return { options, unitsWithoutMenu, excluded };
  }, [visible, selected, menuFor, beds]);

  // Keep the box's value inside what it actually offers. Without this, changing
  // the selection can leave `bulkOption` pointing at a regime that just dropped
  // out of the intersection: the box renders blank while still holding a value
  // that would be sent.
  useEffect(() => {
    if (bulkChoice.options.length === 0) {
      if (bulkOption !== '') setBulkOption('');
      return;
    }
    if (!bulkChoice.options.some((o) => o.code === bulkOption)) {
      setBulkOption(bulkChoice.options[0].code);
    }
  }, [bulkChoice, bulkOption]);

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
      // A rejection means the menus moved between loading this screen and
      // pressing the button — the box only offers what every selected ward
      // serves. Say so, and keep the reason visible rather than burying it
      // under a success note.
      if (res.rejected > 0) {
        setError(
          t('meal.orders.bulkRejected', {
            count: res.rejected,
            reasons: res.rejected_reasons.join(' '),
          }),
        );
      } else {
        setError(null);
      }
      if (res.done > 0) setNote(t('meal.orders.bulkApplied', { count: res.done }));
      setSelected(new Set());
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

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="meal_orders" units={exportUnits(unitFilter, boot)} />}
      >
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
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="ord-scope" />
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

      <SummaryStrip
        stats={[
          { value: roster.length, label: t('meal.orders.inWard') },
          { value: ordered.length, label: t('meal.orders.ordered') },
          {
            value: notOrdered,
            label: t('meal.orders.notOrdered'),
            tone: notOrdered > 0 ? 'warn' : 'default',
          },
          {
            value: companionTrays,
            label: t('meal.orders.companionTrays'),
            hideWhenZero: true,
          },
        ]}
      />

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
              disabled={bulkBusy || bulkChoice.options.length === 0}
              onChange={(e) => setBulkOption(e.target.value)}
            >
              {bulkChoice.options.length === 0 ? (
                <option value="">{t('meal.orders.bulkNoOption')}</option>
              ) : (
                bulkChoice.options.map((opt) => (
                  <option key={opt.code} value={opt.code}>
                    {opt.label}
                  </option>
                ))
              )}
            </select>
          </div>
          <button
            className="primary"
            disabled={bulkBusy || bulkChoice.options.length === 0}
            title={
              bulkChoice.options.length === 0
                ? t('meal.orders.bulkApplyBlocked')
                : undefined
            }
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
          {/* A blank box reads as a broken control. These say what is missing and
              where to fix it, so an empty choice list is a fact about the menus
              rather than a fault in the screen. */}
          {bulkChoice.unitsWithoutMenu.length > 0 && (
            <p className="bulk-hint warn" role="status">
              {t('meal.orders.bulkNoMenuUnits', {
                units: bulkChoice.unitsWithoutMenu.join(', '),
                meal: t(`meal.meal.${meal}`),
              })}
            </p>
          )}
          {bulkChoice.excluded.length > 0 && (
            <p className="bulk-hint" role="status">
              {bulkChoice.excluded
                .map((x) =>
                  t('meal.orders.bulkRegimeExcluded', {
                    regime: x.label,
                    units: x.missingIn.join(', '),
                  }),
                )
                .join(' ')}
            </p>
          )}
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
