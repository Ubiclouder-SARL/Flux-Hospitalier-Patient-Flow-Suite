/**
 * The prestataires registry.
 *
 * A provider is the person or company that actually shows up. They carry
 * the catalogue lines they deliver and own a weekly window with a hard
 * daily ceiling — a ceiling, not a fence: a day with no declaration is not
 * "closed", it is simply unbounded, which is why an empty cell here says
 * "non déclaré" rather than borrowing the visiting grid's red.
 *
 * The registry is hospital-wide on purpose: the hairdresser who works in
 * both buildings is one row, not two. So the périmètre cannot filter the
 * list without making the same person vanish from a building where they
 * plainly work — it filters the *activity* shown against each row
 * instead. The week's load counts only the appointments whose unit
 * passes `unitInScope`.
 *
 * Rental lines never enter the services picker. A rented fridge has no
 * time slot and nobody shows up with it on Tuesday morning; attaching one
 * to a provider is how a fridge ends up booked into a barber's half hour.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Bootstrap, CatalogItem, PlanningProvider, ProviderView } from '../../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** Monday first — the convention `day_of_week` is written in. */
const WEEK = [0, 1, 2, 3, 4, 5, 6];

export function ServiceProvidersPage({ boot }: Props) {
  const { t } = useTranslation();
  const [providers, setProviders] = useState<ProviderView[]>([]);
  const [catalog, setCatalog] = useState<CatalogItem[]>([]);
  const [planning, setPlanning] = useState<PlanningProvider[]>([]);
  const [scope, setScope] = useState('');
  const [query, setQuery] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  // The editor mirrors the selected provider, or an empty slate for a new
  // one. There is no partial-update path: the save sends the whole record.
  const [name, setName] = useState('');
  const [kind, setKind] = useState<'internal' | 'external'>('external');
  const [contact, setContact] = useState('');
  const [isActive, setIsActive] = useState(true);
  const [codes, setCodes] = useState<string[]>([]);

  // The week cell currently open for editing, and its draft values.
  const [editDay, setEditDay] = useState<number | null>(null);
  const [starts, setStarts] = useState('09:00');
  const [ends, setEnds] = useState('17:00');
  const [maxAppts, setMaxAppts] = useState('4');

  const load = useCallback(async () => {
    try {
      const [p, c, plan] = await Promise.all([
        api.services.providers(),
        api.services.catalog({ active: true }),
        api.services.planning({ days: 7 }),
      ]);
      setProviders(p);
      setCatalog(c);
      setPlanning(plan.providers);
      setError(null);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'services', () => void load(), ['booking.', 'bed.']), () => void load());

  // Only appointment-shaped catalogue lines can hang off a provider.
  const bookable = useMemo(
    () => catalog.filter((i) => i.is_active && i.category !== 'rental'),
    [catalog],
  );

  const planningById = useMemo(() => {
    const m = new Map<string, PlanningProvider>();
    for (const p of planning) m.set(p.id, p);
    return m;
  }, [planning]);

  /**
   * The coming week per provider, as seen from the current périmètre. The
   * registry itself is never filtered — a provider belongs to the whole
   * hospital — but the load shown against the row counts only the
   * appointments whose unit is inside the scope the viewer chose.
   */
  const loadByProvider = useMemo(() => {
    const m = new Map<string, { booked: number; capacity: number }>();
    for (const p of providers) {
      let booked = 0;
      let capacity = 0;
      for (const day of planningById.get(p.id)?.days ?? []) {
        if (day.max != null) capacity += day.max;
        booked += day.listed.filter((a) => unitInScope(scope, a.unit_id, boot)).length;
      }
      m.set(p.id, { booked, capacity });
    }
    return m;
  }, [providers, planningById, scope, boot]);

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return providers
      .filter((p) => !q || p.name.toLowerCase().includes(q))
      .sort((a, b) => a.name.localeCompare(b.name));
  }, [providers, query]);

  const selected = useMemo(
    () => providers.find((p) => p.id === selectedId) ?? null,
    [providers, selectedId],
  );

  const withDeclaredDay = visible.filter((p) => p.hours.length > 0).length;
  const bookedInScope = visible.reduce(
    (sum, p) => sum + (loadByProvider.get(p.id)?.booked ?? 0),
    0,
  );

  function select(p: ProviderView) {
    setSelectedId(p.id);
    setName(p.name);
    setKind(p.kind);
    setContact(p.contact ?? '');
    setIsActive(p.is_active);
    // Keep the codes the provider already carries even when they are not
    // in the bookable list: the save is a full replace, and silently
    // dropping a line the editor never showed would be an edit nobody
    // made.
    setCodes(p.services.map((s) => s.code));
    setEditDay(null);
    setNote(null);
  }

  function startNew() {
    setSelectedId(null);
    setName('');
    setKind('external');
    setContact('');
    setIsActive(true);
    setCodes([]);
    setEditDay(null);
    setNote(null);
  }

  async function save() {
    const trimmed = name.trim();
    if (!trimmed || busy) return;
    setBusy(true);
    try {
      const saved = await api.services.upsertProvider({
        name: trimmed,
        kind,
        contact: contact.trim() || null,
        is_active: isActive,
        service_codes: codes,
      });
      setNote(t('service.providers.saved', { name: saved.name }));
      setSelectedId(saved.id);
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove() {
    if (!selected || busy) return;
    if (!window.confirm(t('service.providers.removeConfirm', { name: selected.name }))) return;
    setBusy(true);
    try {
      await api.services.deleteProvider(selected.id);
      setNote(t('service.providers.deleted', { name: selected.name }));
      setSelectedId(null);
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  /** Open a cell for editing, pre-filled from whatever is already declared. */
  function openDay(d: number) {
    if (editDay === d) {
      setEditDay(null);
      return;
    }
    const h = selected?.hours.find((x) => x.day_of_week === d);
    setStarts(h?.starts ?? '09:00');
    setEnds(h?.ends ?? '17:00');
    setMaxAppts(String(h?.max_appts ?? 4));
    setEditDay(d);
  }

  async function saveDay(d: number) {
    if (!selected || busy) return;
    const max = Number(maxAppts) || 1;
    setBusy(true);
    try {
      await api.services.setProviderHours(selected.id, {
        day_of_week: d,
        starts,
        ends,
        max_appts: max,
      });
      setNote(t('service.providers.daySaved', { day: t(`visit.day.${d}`), starts, ends, max }));
      setEditDay(null);
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function clearDay(d: number) {
    if (!selected || busy) return;
    setBusy(true);
    try {
      await api.services.clearProviderHours(selected.id, d);
      setNote(t('service.providers.dayCleared', { day: t(`visit.day.${d}`) }));
      setEditDay(null);
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  function toggleCode(code: string, on: boolean) {
    setCodes((prev) => (on ? [...prev, code] : prev.filter((c) => c !== code)));
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('service.providers.title')}</h1>
        <p className="muted">{t('service.providers.subtitle')}</p>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        busy={busy}
        actions={<ExportButton dataset="providers" />}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="pv-scope" />
        <div className="filter-group search-group">
          <label htmlFor="pv-q">{t('common.search')}</label>
          <input
            id="pv-q"
            type="search"
            value={query}
            placeholder={t('service.providers.namePlaceholder')}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <div className="filter-group fleet-add">
          <button className="primary" disabled={busy} onClick={startNew}>
            {t('service.providers.newProvider')}
          </button>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <SummaryStrip
        stats={[
          { value: visible.length, label: t('service.providers.title') },
          { value: withDeclaredDay, label: t('service.providers.week') },
          { value: bookedInScope, label: t('service.bookings.upcoming') },
        ]}
      />

      <div className="card">
        {visible.length === 0 ? (
          <div className="empty">{t('service.providers.empty')}</div>
        ) : (
          visible.map((p) => {
            const weekLoad = loadByProvider.get(p.id) ?? { booked: 0, capacity: 0 };
            return (
              <button
                key={p.id}
                type="button"
                className={`provider-row${p.id === selectedId ? ' selected' : ''}${p.is_active ? '' : ' retired'}`}
                aria-pressed={p.id === selectedId}
                disabled={busy}
                onClick={() => select(p)}
              >
                <span className="provider-name">{p.name}</span>
                <span className={p.kind === 'internal' ? 'chip' : 'chip muted'}>
                  {p.kind === 'internal'
                    ? t('service.providers.kindInternal')
                    : t('service.providers.kindExternal')}
                </span>
                {p.contact && <span className="chip muted">{p.contact}</span>}
                {p.services.map((s) => (
                  <span key={s.id} className="chip">
                    {s.label}
                  </span>
                ))}
                <span className="chip">
                  {t('service.providers.openDays', { count: p.hours.length })}
                </span>
                {weekLoad.capacity > 0 ? (
                  <span className="chip">
                    {t('service.planning.load', { booked: weekLoad.booked, max: weekLoad.capacity })}
                  </span>
                ) : (
                  <span className="chip muted">{t('service.planning.unbounded')}</span>
                )}
                {!p.is_active && (
                  <span className="chip no-menu">{t('service.providers.inactive')}</span>
                )}
              </button>
            );
          })
        )}
      </div>

      <div className="card">
        <h2>{selected ? selected.name : t('service.providers.newProvider')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="pv-name">{t('service.providers.name')}</label>
            <input
              id="pv-name"
              type="text"
              value={name}
              placeholder={t('service.providers.namePlaceholder')}
              disabled={busy}
              onChange={(e) => setName(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="pv-kind">{t('service.providers.kind')}</label>
            <select
              id="pv-kind"
              value={kind}
              disabled={busy}
              onChange={(e) => setKind(e.target.value as 'internal' | 'external')}
            >
              <option value="internal">{t('service.providers.kindInternal')}</option>
              <option value="external">{t('service.providers.kindExternal')}</option>
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="pv-contact">{t('service.providers.contact')}</label>
            <input
              id="pv-contact"
              type="text"
              value={contact}
              placeholder={t('service.providers.contactPlaceholder')}
              disabled={busy}
              onChange={(e) => setContact(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="pv-active">{t('service.providers.active')}</label>
            <span className="filter-check">
              <input
                id="pv-active"
                type="checkbox"
                checked={isActive}
                disabled={busy}
                onChange={(e) => setIsActive(e.target.checked)}
              />
            </span>
          </div>
        </div>

        <div className="menu-options">
          <div className="filter-group">
            <label>{t('service.providers.services')}</label>
            <span className="muted">{t('service.providers.servicesHint')}</span>
          </div>
          {bookable.map((i) => (
            <label key={i.id} className="inline-check">
              <input
                type="checkbox"
                checked={codes.includes(i.code)}
                disabled={busy}
                onChange={(e) => toggleCode(i.code, e.target.checked)}
              />{' '}
              {i.label} <span className="chip">{i.code}</span>
            </label>
          ))}
        </div>

        <div className="menu-form-row">
          <div className="filter-group fleet-add">
            <button className="primary" disabled={busy || !name.trim()} onClick={() => void save()}>
              {t('service.providers.save')}
            </button>
          </div>
          {selected && (
            <div className="filter-group fleet-add">
              <button className="ghost danger" disabled={busy} onClick={() => void remove()}>
                {t('service.providers.remove')}
              </button>
            </div>
          )}
        </div>
      </div>

      <div className="card">
        <h2>{t('service.providers.week')}</h2>
        <p className="muted">{t('service.providers.weekHint')}</p>
        {!selected ? (
          <div className="empty">{t('service.providers.selectFirst')}</div>
        ) : (
          <>
            {selected.hours.length === 0 && (
              <p className="save-note">{t('service.providers.ungated')}</p>
            )}
            <div className="week-grid">
              {WEEK.map((d) => {
                const h = selected.hours.find((x) => x.day_of_week === d);
                return (
                  <div key={d} className={`week-cell${h ? ' configured' : ' closed'}`}>
                    <div className="week-day">{t(`visit.day.${d}`)}</div>
                    {editDay === d ? (
                      <>
                        <div className="filter-group">
                          <label htmlFor={`pv-from-${d}`}>{t('service.providers.from')}</label>
                          <input
                            id={`pv-from-${d}`}
                            type="time"
                            value={starts}
                            disabled={busy}
                            onChange={(e) => setStarts(e.target.value)}
                          />
                        </div>
                        <div className="filter-group">
                          <label htmlFor={`pv-to-${d}`}>{t('service.providers.to')}</label>
                          <input
                            id={`pv-to-${d}`}
                            type="time"
                            value={ends}
                            disabled={busy}
                            onChange={(e) => setEnds(e.target.value)}
                          />
                        </div>
                        <div className="filter-group">
                          <label htmlFor={`pv-max-${d}`}>{t('service.providers.capacity')}</label>
                          <input
                            id={`pv-max-${d}`}
                            type="number"
                            min={1}
                            value={maxAppts}
                            disabled={busy}
                            onChange={(e) => setMaxAppts(e.target.value)}
                          />
                        </div>
                        <div className="week-form-actions">
                          <button className="primary" disabled={busy} onClick={() => void saveDay(d)}>
                            {t('service.providers.saveDay')}
                          </button>
                          <button className="ghost" disabled={busy} onClick={() => setEditDay(null)}>
                            {t('common.cancel')}
                          </button>
                        </div>
                      </>
                    ) : h ? (
                      <>
                        <button type="button" className="ghost week-hours" onClick={() => openDay(d)}>
                          {h.starts} – {h.ends}
                        </button>
                        <div className="week-max">
                          {h.max_appts} · {t('service.providers.capacity')}
                        </div>
                        <button
                          type="button"
                          className="ghost week-clear"
                          disabled={busy}
                          onClick={() => void clearDay(d)}
                        >
                          {t('service.providers.clearDay')}
                        </button>
                      </>
                    ) : (
                      <button type="button" className="ghost week-max" onClick={() => openDay(d)}>
                        {t('service.providers.undeclared')}
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}
      </div>
    </>
  );
}
