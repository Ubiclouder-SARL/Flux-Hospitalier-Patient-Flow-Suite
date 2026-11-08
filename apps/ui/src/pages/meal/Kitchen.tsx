/**
 * The kitchen's own screen: what to cook, and what is already done.
 *
 * The counts come from the server's aggregate rather than being totalled here,
 * because a kitchen counting trays off a long list is a kitchen that
 * miscounts at 11:40. The per-order rows sit underneath each unit so the
 * person who has just loaded a trolley can mark their line without leaving
 * the page the number came from.
 *
 * Trays, not orders: an order with a companion is two trays, and the number
 * on this screen is the number of things that have to exist.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { PrintButton, printDate } from '../../print';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { MEALS, defaultMeal, hospitalClock } from './shared';
import type { Bootstrap, KitchenUnit, Meal, MealOrder } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function MealKitchenPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const [date, setDate] = useState(() => hospitalClock(tz).date);
  const [meal, setMeal] = useState<Meal | ''>(() => defaultMeal(hospitalClock(tz).hour));
  const [lines, setLines] = useState<KitchenUnit[]>([]);
  const [orders, setOrders] = useState<MealOrder[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [k, o] = await Promise.all([
        api.repas.kitchen({ date, meal: meal || undefined }),
        api.repas.orders({ date, meal: meal || undefined }),
      ]);
      setLines(k);
      setOrders(o);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [date, meal]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'repas', () => void load(), ['bed.']), () => void load());

  // Group the individual orders by the same key the aggregate uses, so the
  // rows under a card are provably the rows the card counted.
  const rowsByUnit = useMemo(() => {
    const m = new Map<string, MealOrder[]>();
    for (const o of orders) {
      if (o.status === 'cancelled') continue;
      const key = o.unit_id ?? '__none__';
      const list = m.get(key) ?? [];
      list.push(o);
      m.set(key, list);
    }
    for (const list of m.values()) {
      list.sort(
        (a, b) =>
          (a.room_label ?? '').localeCompare(b.room_label ?? '') ||
          (a.bed_label ?? '').localeCompare(b.bed_label ?? ''),
      );
    }
    return m;
  }, [orders]);

  async function setStatus(o: MealOrder, status: string) {
    setBusy(o.id);
    try {
      await api.repas.setOrderStatus(o.id, status);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const totalTrays = lines.reduce((n, l) => n + l.trays, 0);
  const totalPending = lines.reduce((n, l) => n + l.pending, 0);
  const totalPrepared = lines.reduce((n, l) => n + l.prepared, 0);

  return (
    <>
      <div className="page-head">
        <h1>{t('meal.kitchen.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.kitchen.title', 'Bon de production des repas'),
              subtitle: `${printDate(date)} · ${meal ? t(`meal.meal.${meal}`) : t('meal.kitchen.allMeals')}`,
              fields: [
                {
                  label: t('meal.kitchen.trays'),
                  value: String(totalTrays),
                  strong: true,
                },
                {
                  label: t('print.kitchen.pending', 'À préparer'),
                  value: String(totalPending),
                },
                {
                  label: t('print.kitchen.prepared', 'Préparés'),
                  value: String(totalPrepared),
                },
              ],
              tables: [
                {
                  heading: t('print.kitchen.byUnit', 'Par unité'),
                  columns: [
                    t('common.unit'),
                    t('meal.menus.meal'),
                    t('meal.kitchen.trays'),
                    t('print.kitchen.pending', 'À préparer'),
                    t('print.kitchen.prepared', 'Préparés'),
                    t('print.kitchen.options', 'Régimes'),
                  ],
                  rows: lines.map((l) => [
                    l.name || t('meal.kitchen.unassignedUnit'),
                    t(`meal.meal.${l.meal}`),
                    String(l.trays),
                    String(l.pending),
                    String(l.prepared),
                    l.options.map((o) => `${o.code} ×${o.count}`).join(', ') || '—',
                  ]),
                },
                {
                  heading: t('print.kitchen.byBed', 'Par lit'),
                  columns: [
                    t('common.unit'),
                    t('common.room'),
                    t('common.bed'),
                    t('common.patient'),
                    t('print.kitchen.option', 'Régime'),
                    t('common.notes'),
                  ],
                  rows: orders
                    .filter((o) => o.status !== 'cancelled')
                    .map((o) => [
                      o.unit_name ?? '—',
                      o.room_label ?? '—',
                      o.bed_label ?? '—',
                      o.patient_name + (o.companion ? ` (+ ${t('common.companion')})` : ''),
                      o.option_code ?? '—',
                      o.note ?? '',
                    ]),
                },
              ],
              signature: t('print.kitchen.signature', 'Cuisine — remis à'),
            })}
          />
        </div>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <div className="filter-group">
          <label htmlFor="kit-date">{t('common.date')}</label>
          <input
            id="kit-date"
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
            aria-label={t('meal.orders.date')}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="kit-meal">{t('meal.menus.meal')}</label>
          <select id="kit-meal" value={meal} onChange={(e) => setMeal(e.target.value as Meal | '')}>
            <option value="">{t('meal.kitchen.allMeals')}</option>
            {MEALS.map((m) => (
              <option key={m} value={m}>
                {t(`meal.meal.${m}`)}
              </option>
            ))}
          </select>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      <SummaryStrip
        stats={[
          { value: totalTrays, label: t('meal.kitchen.trays') },
          {
            value: totalPending,
            label: t('meal.kitchen.toCook'),
            tone: totalPending > 0 ? 'warn' : 'default',
          },
          { value: totalPrepared, label: t('meal.kitchen.ready') },
        ]}
      />

      {lines.length === 0 ? (
        <div className="card">
          <div className="empty">{t('meal.kitchen.empty')}</div>
        </div>
      ) : (
        lines.map((l) => {
          const key = l.unit_id ?? '__none__';
          const rows = rowsByUnit.get(key) ?? [];
          return (
            <div className="card kitchen-unit" key={`${key}-${l.meal}`}>
              <div className="kitchen-head">
                <h2>
                  {l.name || t('meal.kitchen.unassignedUnit')}
                  <span className="chip">{t(`meal.meal.${l.meal}`)}</span>
                </h2>
                <div className="kitchen-counts">
                  <span className="kitchen-trays">
                    <b>{l.trays}</b>
                    <span>{t('meal.kitchen.trays')}</span>
                  </span>
                  <span className={`kitchen-split${l.pending > 0 ? ' warn' : ''}`}>
                    {t('meal.kitchen.split', { pending: l.pending, prepared: l.prepared })}
                  </span>
                </div>
              </div>

              <div className="kitchen-options">
                {l.options.map((o) => (
                  <span className="chip kitchen-option" key={o.code}>
                    {o.code} <b>{o.count}</b>
                  </span>
                ))}
              </div>

              {rows.length > 0 && (
                <table className="kitchen-rows">
                  <thead>
                    <tr>
                      <th>{t('meal.orders.patient')}</th>
                      <th>{t('meal.orders.where')}</th>
                      <th>{t('meal.orders.option')}</th>
                      <th>{t('meal.orders.note')}</th>
                      <th></th>
                    </tr>
                  </thead>
                  <tbody>
                    {rows.map((o) => (
                      <tr key={o.id} className={o.status}>
                        <td>
                          {o.patient_name}
                          {o.companion && (
                            <span className="chip companion">
                              <Icon name="family" size={13} /> +1
                            </span>
                          )}
                        </td>
                        <td className="muted">
                          {[o.room_label, o.bed_label].filter(Boolean).join(' · ') || '—'}
                        </td>
                        <td>{o.option_code ?? t('meal.orders.standardOption')}</td>
                        <td className="muted">{o.note ?? ''}</td>
                        <td className="kitchen-row-actions">
                          {o.status === 'pending' && (
                            <button
                              className="primary"
                              disabled={busy === o.id}
                              onClick={() => void setStatus(o, 'prepared')}
                            >
                              {t('meal.kitchen.markPrepared')}
                            </button>
                          )}
                          {o.status === 'prepared' && (
                            <button
                              className="primary"
                              disabled={busy === o.id}
                              onClick={() => void setStatus(o, 'delivered')}
                            >
                              {t('meal.kitchen.markDelivered')}
                            </button>
                          )}
                          {o.status === 'delivered' && (
                            <span className="meal-status delivered">
                              {t('meal.orderStatus.delivered')}
                            </span>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          );
        })
      )}
    </>
  );
}
