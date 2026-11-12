/**
 * The menu board.
 *
 * A menu is per unit, per day, per meal — the same shape the order slots have,
 * which is what lets the ward screen offer a real choice instead of a free
 * text box. `ordered` is shown next to each menu because the first question a
 * catering office asks about a menu is "did anyone actually use it".
 *
 * Options are code + label pairs rather than a fixed set of columns: a fixed
 * set would be wrong for half the hospital, and the number of choices varies
 * by unit and by day.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { MEALS, defaultMeal, hospitalClock } from './shared';
import type { Bootstrap, Meal, MealMenu, MenuOption } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function MealMenusPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const [date, setDate] = useState(() => hospitalClock(tz).date);
  const [menus, setMenus] = useState<MealMenu[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const [unitId, setUnitId] = useState('');
  const [meal, setMeal] = useState<Meal>(() => defaultMeal(hospitalClock(tz).hour));
  const [title, setTitle] = useState('');
  const [options, setOptions] = useState<MenuOption[]>([]);
  const [showRetired, setShowRetired] = useState(false);

  const load = useCallback(async () => {
    try {
      setMenus(await api.repas.menus({ date, include_retired: showRetired || undefined }));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [date, showRetired]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'repas', () => void load()), () => void load());

  const units = useMemo(
    () => [...boot.units].sort((a, b) => a.name.localeCompare(b.name)),
    [boot.units],
  );

  const grouped = useMemo(() => {
    const m = new Map<string, MealMenu[]>();
    for (const menu of menus) {
      const list = m.get(menu.unit_name) ?? [];
      list.push(menu);
      m.set(menu.unit_name, list);
    }
    const order = MEALS.map((x, i) => [x, i] as const);
    for (const list of m.values()) {
      const rank = new Map(order);
      list.sort((a, b) => (rank.get(a.meal) ?? 9) - (rank.get(b.meal) ?? 9));
    }
    return m;
  }, [menus]);

  function addOption() {
    setOptions((prev) => [...prev, { code: '', label: '' }]);
  }

  function patchOption(i: number, patch: Partial<MenuOption>) {
    setOptions((prev) => prev.map((o, idx) => (idx === i ? { ...o, ...patch } : o)));
  }

  function removeOption(i: number) {
    setOptions((prev) => prev.filter((_, idx) => idx !== i));
  }

  const cleanOptions = options.filter((o) => o.code.trim() !== '' && o.label.trim() !== '');

  async function create() {
    if (!unitId || !title.trim()) return;
    setBusy(true);
    try {
      await api.repas.createMenu({
        date,
        meal,
        unit_id: unitId,
        title: title.trim(),
        options: cleanOptions,
      });
      setNote(t('meal.menus.created', { title: title.trim() }));
      setTitle('');
      setOptions([]);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const coveredMeals = new Set(menus.map((m) => m.meal)).size;

  /**
   * Retire a menu, or bring it back.
   *
   * Retiring rather than deleting: orders point at the menu, and a tray that
   * was cooked and served is a fact that should not be editable history.
   */
  async function toggle(m: MealMenu) {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      const res = await api.repas.toggleMenu(m.id);
      setNote(
        res.is_active
          ? t('meal.menus.restored', { title: m.title })
          : t('meal.menus.retired', { title: m.title }),
      );
      // Retiring hides the card unless the retired filter is on, so say so
      // rather than letting the card vanish with no explanation.
      if (!res.is_active && !showRetired) setNote(t('meal.menus.retiredHidden', { title: m.title }));
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('meal.menus.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()} actions={<ExportButton dataset="menus" />}>
        <div className="filter-group">
          <label htmlFor="men-date">{t('common.date')}</label>
          <input
            id="men-date"
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
            aria-label={t('meal.orders.date')}
          />
        </div>
        <div className="filter-group">
          <label>
            <input
              type="checkbox"
              checked={showRetired}
              onChange={(e) => setShowRetired(e.target.checked)}
            />{' '}
            {t('meal.menus.showRetired')}
          </label>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <div className="card menu-form">
        <h2>{t('meal.menus.newMenu')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="menu-unit">{t('meal.menus.unit')}</label>
            <select id="menu-unit" value={unitId} onChange={(e) => setUnitId(e.target.value)}>
              <option value="">{t('common.select')}</option>
              {units.map((u) => (
                <option key={u.id} value={u.id}>
                  {u.name}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="menu-meal">{t('meal.menus.meal')}</label>
            <select id="menu-meal" value={meal} onChange={(e) => setMeal(e.target.value as Meal)}>
              {MEALS.map((m) => (
                <option key={m} value={m}>
                  {t(`meal.meal.${m}`)}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group menu-title-group">
            <label htmlFor="menu-title">{t('meal.menus.titleField')}</label>
            <input
              id="menu-title"
              type="text"
              value={title}
              placeholder={t('meal.menus.titlePlaceholder')}
              onChange={(e) => setTitle(e.target.value)}
            />
          </div>
        </div>

        <div className="menu-options">
          <div className="menu-options-head">
            <span>{t('meal.menus.options')}</span>
            <button className="ghost" onClick={addOption}>
              {t('meal.menus.addOption')}
            </button>
          </div>
          {options.length === 0 && (
            <p className="muted menu-no-options">{t('meal.menus.noOptionsHint')}</p>
          )}
          {options.map((o, i) => (
            <div className="menu-option-row" key={i}>
              <input
                type="text"
                value={o.code}
                placeholder={t('meal.menus.codePlaceholder')}
                onChange={(e) => patchOption(i, { code: e.target.value })}
              />
              <input
                type="text"
                value={o.label}
                placeholder={t('meal.menus.labelPlaceholder')}
                onChange={(e) => patchOption(i, { label: e.target.value })}
              />
              <button className="ghost" onClick={() => removeOption(i)} aria-label={t('common.delete')}>
                ×
              </button>
            </div>
          ))}
        </div>

        <div className="menu-form-actions">
          <button
            className="primary"
            disabled={busy || !unitId || !title.trim()}
            onClick={() => void create()}
          >
            {t('meal.menus.saveMenu')}
          </button>
        </div>
      </div>

      {menus.length === 0 ? (
        <div className="card">
          <div className="empty">{t('meal.menus.empty')}</div>
        </div>
      ) : (
        <div className="card">
          <h2>
            {t('meal.menus.forDate', { date })}
            <span className="muted"> · {t('meal.menus.mealsCovered', { count: coveredMeals })}</span>
          </h2>
          {[...grouped.entries()].map(([unitName, list]) => (
            <section className="menu-unit" key={unitName}>
              <h3>{unitName}</h3>
              <div className="menu-grid">
                {list.map((m) => (
                  <div className={`menu-card${m.is_active ? '' : ' retired'}`} key={m.id}>
                    <div className="menu-card-head">
                      <span className="menu-meal-group">
                        <span className="menu-meal">{t(`meal.meal.${m.meal}`)}</span>
                        {/* A retired card has to look retired. Without the marker
                            the only way to tell is which button it offers, and
                            that is a worse question to ask of a glance. */}
                        {!m.is_active && (
                          <span className="chip no-menu">{t('meal.menus.retiredChip')}</span>
                        )}
                      </span>
                      <span
                        className={`menu-ordered${m.ordered > 0 ? '' : ' zero'}`}
                        title={t('meal.menus.orderedHint')}
                      >
                        {m.ordered}
                      </span>
                    </div>
                    <div className="menu-card-title">{m.title}</div>
                    {m.options.length > 0 ? (
                      <div className="menu-card-options">
                        {m.options.map((o) => (
                          <span className="chip" key={o.code}>
                            {o.label}
                          </span>
                        ))}
                      </div>
                    ) : (
                      <div className="muted menu-card-options">{t('meal.menus.standardOnly')}</div>
                    )}
                    <div className="menu-card-actions">
                      <button
                        className={m.is_active ? 'danger' : 'ghost'}
                        disabled={busy}
                        onClick={() => void toggle(m)}
                      >
                        {m.is_active
                          ? t('meal.menus.retireAction')
                          : t('meal.menus.restoreAction')}
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            </section>
          ))}
        </div>
      )}
    </>
  );
}
