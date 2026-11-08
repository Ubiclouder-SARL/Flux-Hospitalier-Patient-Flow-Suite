/**
 * The day's service appointments.
 *
 * A booking is a time slot with a provider attached, so the screen is a
 * timeline rather than a list: the hairdresser at ten, the podiatrist at
 * half past eleven. Grouping by hour makes the collisions visible — two
 * bookings for the same provider in the same hour is the thing you want to
 * see before the provider arrives, not after.
 *
 * Rentable items are excluded from the picker on purpose. A fridge has no time
 * slot and no provider showing up; sending it to a barber's calendar is how a
 * fridge ends up booked for half an hour.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { StayPicker } from '../../components/StayPicker';
import { useBedIndex } from '../../hooks/useBedIndex';
import { hospitalClock, hourInZone, timeInZone, zonedIso } from '../../hospitalTime';
import type { Bootstrap, CatalogItem, ServiceBooking, StayView } from '../../types';
import { FilterBar } from '../../components/FilterBar';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** Transitions offered from each booking state. */
function nextStatuses(s: string): string[] {
  if (s === 'booked') return ['confirmed', 'cancelled'];
  if (s === 'confirmed') return ['done', 'no_show', 'cancelled'];
  return [];
}

export function ServiceBookingsPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const [date, setDate] = useState(() => hospitalClock(tz).date);
  const [bookings, setBookings] = useState<ServiceBooking[]>([]);
  const [catalog, setCatalog] = useState<CatalogItem[]>([]);
  const [stays, setStays] = useState<StayView[]>([]);
  const [unitFilter, setUnitFilter] = useState('');
  const [showClosed, setShowClosed] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const [itemId, setItemId] = useState('');
  const [stayId, setStayId] = useState('');
  const [time, setTime] = useState('10:00');

  // Bed and unit labels are what disambiguate two patients with the same name
  // at a desk, so the picker needs them, not just the name.
  const { label: bedLabel, unitName } = useBedIndex();

  const load = useCallback(async () => {
    try {
      const [b, c, s] = await Promise.all([
        api.services.bookings({ from: date, to: date }),
        api.services.catalog({ active: true }),
        api.stays(),
      ]);
      setBookings(b);
      setCatalog(c);
      setStays(s.filter((x) => x.status === 'active'));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [date]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'services', () => void load(), ['bed.', 'stay.']), () => void load());

  const units = useMemo(
    () => [...boot.units].sort((a, b) => a.name.localeCompare(b.name)),
    [boot.units],
  );

  const visible = useMemo(() => {
    const rows = bookings.filter(
      (b) =>
        (!unitFilter || b.unit_id === unitFilter) &&
        (showClosed || !['cancelled', 'no_show'].includes(b.status)),
    );
    return rows.sort((a, b) => new Date(a.scheduled_at).getTime() - new Date(b.scheduled_at).getTime());
  }, [bookings, unitFilter, showClosed]);

  const hours = useMemo(() => {
    const m = new Map<string, ServiceBooking[]>();
    for (const b of visible) {
      // Bucketed in hospital time, not the browser's: a dispatcher filling
      // this in from another zone should still see the ward's own day.
      const key = hourInZone(b.scheduled_at, tz);
      const list = m.get(key) ?? [];
      list.push(b);
      m.set(key, list);
    }
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0]));
  }, [visible, tz]);

  // Only appointment-shaped catalogue lines belong in this picker.
  const bookable = useMemo(
    () => catalog.filter((i) => i.is_active && i.category !== 'rental'),
    [catalog],
  );

  async function create() {
    if (!itemId || !stayId) return;
    const stay = stays.find((s) => s.id === stayId);
    if (!stay) return;
    setBusy('new');
    try {
      // The operator picked 14:30 *hospital* time; the API stores UTC.
      const when = zonedIso(date, time, tz);
      await api.services.createBooking({
        item_id: itemId,
        patient_id: stay.patient_id,
        stay_id: stay.id,
        scheduled_at: when,
        unit_id: stay.unit_id,
      });
      const item = catalog.find((i) => i.id === itemId);
      setNote(t('service.bookings.created', { item: item?.label ?? '', patient: stay.patient_name }));
      setTime('10:00');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function setStatus(b: ServiceBooking, status: string) {
    setBusy(b.id);
    try {
      await api.services.setBookingStatus(b.id, status);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const active = visible.filter((b) => ['booked', 'confirmed'].includes(b.status));
  const providers = new Set(active.map((b) => b.item_code)).size;

  return (
    <>
      <div className="page-head">
        <h1>{t('service.bookings.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <div className="filter-group">
          <label htmlFor="bkg-date">{t('common.date')}</label>
          <input
            id="bkg-date"
            type="date"
            value={date}
            onChange={(e) => setDate(e.target.value)}
            aria-label={t('service.bookings.date')}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="bkg-unit">{t('common.unit')}</label>
          <select id="bkg-unit" value={unitFilter} onChange={(e) => setUnitFilter(e.target.value)}>
            <option value="">{t('service.bookings.allUnits')}</option>
            {units.map((u) => (
              <option key={u.id} value={u.id}>
                {u.name}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="bkg-closed">{t('service.bookings.showClosed')}</label>
          <span className="filter-check">
            <input
              id="bkg-closed"
              type="checkbox"
              checked={showClosed}
              onChange={(e) => setShowClosed(e.target.checked)}
            />
          </span>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <div className="meal-summary">
        <span className="meal-stat">
          <b>{active.length}</b> {t('service.bookings.upcoming')}
        </span>
        <span className="meal-stat">
          <b>{providers}</b> {t('service.bookings.providers')}
        </span>
        <span className="meal-stat">
          <b>{visible.length}</b> {t('service.bookings.shown')}
        </span>
      </div>

      <div className="card booking-form">
        <h2>{t('service.bookings.newBooking')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="bk-item">{t('service.bookings.service')}</label>
            <select id="bk-item" value={itemId} onChange={(e) => setItemId(e.target.value)}>
              <option value="">{t('common.select')}</option>
              {bookable.map((i) => (
                <option key={i.id} value={i.id}>
                  {i.label} · {i.provider} · {i.duration_min} {t('service.bookings.minutes')}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="bk-stay">{t('service.bookings.patient')}</label>
            <StayPicker
              id="bk-stay"
              stays={stays}
              bedLabel={bedLabel}
              unitName={unitName}
              value={stayId}
              onChange={setStayId}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="bk-time">{t('service.bookings.time')}</label>
            <input id="bk-time" type="time" value={time} onChange={(e) => setTime(e.target.value)} />
          </div>
          <div className="filter-group fleet-add">
            <button
              className="primary"
              disabled={busy === 'new' || !itemId || !stayId}
              onClick={() => void create()}
            >
              {t('service.bookings.book')}
            </button>
          </div>
        </div>
      </div>

      {hours.length === 0 ? (
        <div className="card">
          <div className="empty">{t('service.bookings.empty')}</div>
        </div>
      ) : (
        <div className="card">
          {hours.map(([hour, rows]) => (
            <section className="tp-hour" key={hour}>
              <div className="tp-hour-head">
                <span className="tp-hour-label">{hour}</span>
                <span className="tally">
                  {t('service.bookings.count', { count: rows.length })}
                </span>
              </div>
              <div className="tp-hour-rows">
                {rows.map((b) => (
                  <div className={`tp-row ${b.status}`} key={b.id}>
                    <span className="tp-row-time">{timeInZone(b.scheduled_at, tz)}</span>
                    <span className="tp-row-patient">{b.patient_name}</span>
                    <span className="chip">
                      <Icon name="service" size={13} /> {b.item_label}
                    </span>
                    <span className="chip muted">{b.unit_name ?? '—'}</span>
                    {b.room_label && <span className="chip muted">{b.room_label}</span>}
                    {b.note && <span className="chip muted">{b.note}</span>}
                    <span className={`tp-status ${b.status}`}>
                      {t(`service.bookingStatus.${b.status}`)}
                    </span>
                    <span className="svc-actions">
                      {nextStatuses(b.status).map((s) => (
                        <button
                          key={s}
                          className={s === 'cancelled' ? 'ghost' : s === 'done' ? 'primary' : undefined}
                          disabled={busy === b.id}
                          onClick={() => void setStatus(b, s)}
                        >
                          {t(`service.actions.${s}`)}
                        </button>
                      ))}
                    </span>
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
