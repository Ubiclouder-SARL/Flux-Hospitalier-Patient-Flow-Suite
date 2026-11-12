/**
 * The service catalogue.
 *
 * Two shapes live in one table and the difference is worth keeping visible:
 * an appointment line has a provider and a duration, a rentable line has a
 * pool of units and no time at all. Mixing them is how a fridge gets booked
 * into a barber's half-hour slot.
 *
 * `booked_today` is shown against every line because the first question a
 * ward asks about a service is "can I still get it today".
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, CatalogItem } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function ServiceCatalogPage({ boot }: Props) {
  const { t } = useTranslation();
  const [items, setItems] = useState<CatalogItem[]>([]);
  const [categoryFilter, setCategoryFilter] = useState('');
  const [showInactive, setShowInactive] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const [code, setCode] = useState('');
  const [label, setLabel] = useState('');
  const [category, setCategory] = useState('personal_care');
  const [provider, setProvider] = useState('');
  const [duration, setDuration] = useState('30');
  const [rentable, setRentable] = useState(false);

  const load = useCallback(async () => {
    try {
      setItems(await api.services.catalog());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'services', () => void load()), () => void load());

  const categories = useMemo(
    () => [...new Set(items.map((i) => i.category))].sort(),
    [items],
  );

  const visible = useMemo(
    () =>
      items.filter(
        (i) =>
          (!categoryFilter || i.category === categoryFilter) &&
          (showInactive || i.is_active),
      ),
    [items, categoryFilter, showInactive],
  );

  async function create() {
    if (!code.trim() || !label.trim()) return;
    setBusy(true);
    try {
      await api.services.createItem({
        code: code.trim(),
        label: label.trim(),
        category: rentable ? 'rental' : category,
        provider: provider.trim() || undefined,
        duration_min: Number(duration) || 30,
        rentable,
      });
      setNote(t('service.catalog.created', { label: label.trim() }));
      setCode('');
      setLabel('');
      setProvider('');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const grouped = useMemo(() => {
    const m = new Map<string, CatalogItem[]>();
    for (const i of visible) {
      const list = m.get(i.category) ?? [];
      list.push(i);
      m.set(i.category, list);
    }
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [visible]);

  return (
    <>
      <div className="page-head">
        <h1>{t('service.catalog.title')}</h1>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="service_catalog" />}
      >
        <div className="filter-group">
          <label htmlFor="ctl-cat">{t('service.catalog.category')}</label>
          <select
            id="ctl-cat"
            value={categoryFilter}
            onChange={(e) => setCategoryFilter(e.target.value)}
          >
            <option value="">{t('service.catalog.allCategories')}</option>
            {categories.map((c) => (
              <option key={c} value={c}>
                {t(`service.category.${c}`, { defaultValue: c })}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="ctl-inactive">{t('service.catalog.showInactive')}</label>
          <span className="filter-check">
            <input
              id="ctl-inactive"
              type="checkbox"
              checked={showInactive}
              onChange={(e) => setShowInactive(e.target.checked)}
            />
          </span>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <div className="card catalog-form">
        <h2>{t('service.catalog.newItem')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="ct-code">{t('service.catalog.code')}</label>
            <input
              id="ct-code"
              type="text"
              value={code}
              placeholder={t('service.catalog.codePlaceholder')}
              onChange={(e) => setCode(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="ct-label">{t('service.catalog.label')}</label>
            <input
              id="ct-label"
              type="text"
              value={label}
              placeholder={t('service.catalog.labelPlaceholder')}
              onChange={(e) => setLabel(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="ct-cat">{t('service.catalog.category')}</label>
            <select
              id="ct-cat"
              value={category}
              disabled={rentable}
              onChange={(e) => setCategory(e.target.value)}
            >
              {['grooming', 'wellness'].map((c) => (
                <option key={c} value={c}>
                  {t(`service.category.${c}`)}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="ct-provider">{t('service.catalog.provider')}</label>
            <input
              id="ct-provider"
              type="text"
              value={provider}
              placeholder={t('service.catalog.providerPlaceholder')}
              onChange={(e) => setProvider(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="ct-duration">{t('service.catalog.duration')}</label>
            <input
              id="ct-duration"
              type="number"
              min="0"
              value={duration}
              disabled={rentable}
              onChange={(e) => setDuration(e.target.value)}
            />
          </div>
        </div>
        <div className="catalog-rentable">
          <label className="inline-check">
            <input
              type="checkbox"
              checked={rentable}
              onChange={(e) => setRentable(e.target.checked)}
            />{' '}
            {t('service.catalog.isRentable')}
          </label>
          <button
            className="primary catalog-save"
            disabled={busy || !code.trim() || !label.trim()}
            onClick={() => void create()}
          >
            {t('service.catalog.save')}
          </button>
        </div>
      </div>

      {grouped.length === 0 ? (
        <div className="card">
          <div className="empty">{t('service.catalog.empty')}</div>
        </div>
      ) : (
        <div className="card">
          {grouped.map(([cat, rows]) => (
            <section className="menu-unit" key={cat}>
              <h3>
                {t(`service.category.${cat}`, { defaultValue: cat })}
                <span className="muted catalog-cat-count">
                  {' '}
                  · {t('service.catalog.itemCount', { count: rows.length })}
                </span>
              </h3>
              <div className="catalog-grid">
                {rows.map((i) => (
                  <div
                    className={`catalog-card${i.is_active ? '' : ' inactive'}`}
                    key={i.id}
                  >
                    <div className="catalog-card-head">
                      <span className="catalog-label">{i.label}</span>
                      <span
                        className={`menu-ordered${i.booked_today > 0 ? '' : ' zero'}`}
                        title={t('service.catalog.bookedTodayHint')}
                      >
                        {i.booked_today}
                      </span>
                    </div>
                    <div className="catalog-meta">
                      <span className="chip">{i.code}</span>
                      {i.category === 'rental' ? (
                        <span className="chip companion">
                          <Icon name="asset" size={13} /> {t('service.catalog.rentable')}
                        </span>
                      ) : (
                        <span className="chip">
                          {i.duration_min} {t('service.bookings.minutes')}
                        </span>
                      )}
                      {i.provider && <span className="chip muted">{i.provider}</span>}
                      {!i.is_active && (
                        <span className="chip no-menu">{t('service.catalog.retired')}</span>
                      )}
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
