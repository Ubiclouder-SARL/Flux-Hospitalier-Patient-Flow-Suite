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
import { Fragment, useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { StayPicker } from '../../components/StayPicker';
import { MobilityBadge } from '../../components/MobilitySelect';
import { useBedIndex } from '../../hooks/useBedIndex';
import { hospitalClock, hourInZone, timeInZone, zonedIso } from '../../hospitalTime';
import type {
  Bootstrap,
  CatalogItem,
  MobilityLevel,
  ServiceBooking,
  SkippedDay,
  StayView,
} from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';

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

/**
 * A transport awaiting human confirmation: the trip is pre-filled from the
 * booking and the patient's current stay, and nothing reaches the API until
 * the operator confirms it.
 */
interface TransportProposal {
  bookingId: string;
  patientId: string;
  patientName: string;
  stayId: string;
  mobility: MobilityLevel;
  fromUnitId: string;
  fromUnitName: string;
  toUnitId: string;
  toUnitName: string;
  scheduledAt: string;
  reason: string;
}

/**
 * The transport case for a booking: the patient's current unit — their
 * active stay's unit — against the booking's service unit. Null when either
 * end is unresolvable, when the booking is closed, when the two already
 * match, or when the origin would sit outside the visible périmètre.
 * Never guess: no case, no affordance.
 */
function transportCase(
  b: ServiceBooking,
  currentUnit: Map<string, StayView>,
  scope: string,
  boot: Bootstrap,
): { stay: StayView; fromUnitId: string; toUnitId: string } | null {
  if (!['booked', 'confirmed'].includes(b.status)) return null;
  if (!b.patient_id || !b.unit_id) return null;
  const stay = currentUnit.get(b.patient_id);
  if (!stay?.unit_id || stay.unit_id === b.unit_id) return null;
  if (!unitInScope(scope, stay.unit_id, boot)) return null;
  return { stay, fromUnitId: stay.unit_id, toUnitId: b.unit_id };
}

/** Monday-first, matching `provider_hours.day_of_week` and `visit.day.*`. */
const WEEKDAYS = [0, 1, 2, 3, 4, 5, 6];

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

  // The transport proposal awaiting confirmation, and the rows already
  // proposed so the button never offers a duplicate.
  const [proposal, setProposal] = useState<TransportProposal | null>(null);
  const [proposed, setProposed] = useState<Record<string, boolean>>({});

  const [itemId, setItemId] = useState('');
  const [stayId, setStayId] = useState('');
  const [time, setTime] = useState('10:00');

  // A multi-day request is one decision, so it is made in one form and comes
  // back with what did not happen. `skipped` is kept after the post so the
  // desk reads the week rather than wondering why four days appeared.
  const [multi, setMulti] = useState(false);
  const [toDate, setToDate] = useState('');
  const [weekdays, setWeekdays] = useState<number[]>([]);
  const [skipped, setSkipped] = useState<SkippedDay[]>([]);
  const [series, setSeries] = useState<string | null>(null);
  // How many bookings the series actually wrote. The cancel button needs it:
  // "Annuler la série" without a number asks the operator to destroy an
  // unknown quantity of other people's afternoons.
  const [seriesCount, setSeriesCount] = useState(0);

  // The planning grid hands a day over in the query string; landing on the
  // right day is the whole point of the link.
  const [params] = useSearchParams();
  useEffect(() => {
    const preset = params.get('date');
    if (preset && /^\d{4}-\d{2}-\d{2}$/.test(preset)) setDate(preset);
  }, [params]);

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

  const visible = useMemo(() => {
    const rows = bookings.filter(
      (b) =>
        unitInScope(unitFilter, b.unit_id, boot) &&
        (showClosed || !['cancelled', 'no_show'].includes(b.status)),
    );
    return rows.sort((a, b) => new Date(a.scheduled_at).getTime() - new Date(b.scheduled_at).getTime());
  }, [bookings, unitFilter, showClosed, boot]);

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

  // The patient's current unit is their active stay's unit. The stays list
  // is already loaded for the picker, so the pairing costs no extra request.
  const currentUnitByPatient = useMemo(() => {
    const m = new Map<string, StayView>();
    for (const s of stays) if (!m.has(s.patient_id)) m.set(s.patient_id, s);
    return m;
  }, [stays]);

  const unitDisplayName = useCallback(
    (id: string) => boot.units.find((u) => u.id === id)?.name ?? id,
    [boot],
  );

  async function create() {
    if (!itemId || !stayId) return;
    const stay = stays.find((s) => s.id === stayId);
    if (!stay) return;
    setBusy('new');
    setSkipped([]);
    setSeries(null);
    setSeriesCount(0);
    try {
      if (multi) {
        // One wall-clock time across the whole range: the provider comes at ten
        // every day, not at ten on Monday and half past eleven on Tuesday.
        // Days that cannot take the booking are not errors — the response says
        // which and why, and the created ones stand.
        const res = await api.services.bookingsBulk({
          item_id: itemId,
          patient_id: stay.patient_id,
          stay_id: stay.id,
          unit_id: stay.unit_id,
          from: date,
          to: toDate || date,
          time,
          // Sending all seven is the same as sending nothing; sending nothing
          // is what the backend reads as "every day", so say it that way.
          weekdays: weekdays.length === 7 || weekdays.length === 0 ? null : weekdays,
        });
        const item = catalog.find((i) => i.id === itemId);
        setSeries(res.series_id);
        setSeriesCount(res.created.length);
        setSkipped(res.skipped);
        setNote(
          res.created.length
            ? t('service.bookings.multi.created', {
                count: res.created.length,
                item: item?.label ?? '',
                patient: stay.patient_name,
              })
            : t('service.bookings.multi.noneCreated'),
        );
      } else {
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
      }
      setTime('10:00');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function cancelSeries() {
    if (!series) return;
    // Same rule as every other destructive thing in this app: say what is
    // about to be destroyed, and ask, before doing it. A series is a week of
    // other people's afternoons and one click should not be enough.
    const ok = window.confirm(
      t('service.bookings.multi.seriesCancelConfirm', { count: seriesCount }),
    );
    if (!ok) return;
    setBusy('series');
    try {
      const res = await api.services.cancelSeries(series);
      setNote(t('service.bookings.multi.seriesCancelled', { count: res.cancelled }));
      setSeries(null);
      setSeriesCount(0);
      setSkipped([]);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const skipReason: Record<SkippedDay['reason'], string> = {
    closed: t('service.bookings.multi.reasonClosed'),
    outside_hours: t('service.bookings.multi.reasonOutside'),
    full: t('service.bookings.multi.reasonFull'),
    duplicate: t('service.bookings.multi.reasonDuplicate'),
    not_present: t('service.bookings.multi.reasonNotPresent'),
  };

  function toggleWeekday(d: number) {
    setWeekdays((cur) => (cur.includes(d) ? cur.filter((x) => x !== d) : [...cur, d].sort()));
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

  // One click opens the pre-filled trip for review. The patient record is
  // fetched here — and only here — to snapshot their mobility for the crew;
  // nothing is created until the confirmation lands.
  async function propose(b: ServiceBooking) {
    const c = transportCase(b, currentUnitByPatient, unitFilter, boot);
    if (!c) return;
    setBusy(b.id);
    try {
      const patient = await api.patient(b.patient_id);
      setProposal({
        bookingId: b.id,
        patientId: b.patient_id,
        patientName: b.patient_name,
        stayId: c.stay.id,
        mobility: patient.mobility_level,
        fromUnitId: c.fromUnitId,
        fromUnitName: unitDisplayName(c.fromUnitId),
        toUnitId: c.toUnitId,
        toUnitName: b.unit_name ?? unitDisplayName(c.toUnitId),
        scheduledAt: b.scheduled_at,
        reason: `${t('service.bookings.service')} · ${b.item_label}`,
      });
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function confirmProposal() {
    if (!proposal) return;
    setBusy(proposal.bookingId);
    try {
      await api.transports.createRequest({
        patient_id: proposal.patientId,
        stay_id: proposal.stayId,
        kind: 'internal',
        reason: proposal.reason,
        scheduled_at: proposal.scheduledAt,
        from_unit_id: proposal.fromUnitId,
        to_unit_id: proposal.toUnitId,
        mobility_level: proposal.mobility,
      });
      setProposed((prev) => ({ ...prev, [proposal.bookingId]: true }));
      setProposal(null);
      setNote(t('service.transport.proposed'));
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

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="bookings" units={exportUnits(unitFilter, boot)} />}
      >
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
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="bkg-scope" />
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

      <SummaryStrip
        stats={[
          { value: active.length, label: t('service.bookings.upcoming') },
          { value: providers, label: t('service.bookings.providers') },
          { value: visible.length, label: t('service.bookings.shown') },
        ]}
      />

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
          {multi && (
            <div className="filter-group">
              <label htmlFor="bk-to">{t('service.bookings.multi.toDate')}</label>
              <input
                id="bk-to"
                type="date"
                min={date}
                value={toDate}
                onChange={(e) => setToDate(e.target.value)}
              />
            </div>
          )}
          <div className="filter-group filter-check">
            <label htmlFor="bk-multi">{t('service.bookings.multi.label')}</label>
            <input
              id="bk-multi"
              type="checkbox"
              checked={multi}
              onChange={(e) => {
                const on = e.target.checked;
                setMulti(on);
                if (on && !toDate) {
                  // A week is what "several days" means at a desk; leaving the
                  // end blank would make the checkbox look broken.
                  const end = new Date(`${date}T12:00:00`);
                  end.setDate(end.getDate() + 6);
                  setToDate(end.toISOString().slice(0, 10));
                }
                if (!on) {
                  setToDate('');
                  setWeekdays([]);
                }
              }}
            />
          </div>
          <div className="filter-group fleet-add">
            <button
              className="primary"
              disabled={busy === 'new' || !itemId || !stayId}
              onClick={() => void create()}
            >
              {multi
                ? t('service.bookings.multi.submit')
                : t('service.bookings.book')}
            </button>
          </div>
        </div>

        {multi && (
          <>
            <div className="weekday-chips">
              <span className="weekday-chips-label">{t('service.bookings.multi.weekdays')}</span>
              {WEEKDAYS.map((d) => (
                <button
                  key={d}
                  type="button"
                  className={`chip selectable ${weekdays.length === 0 || weekdays.includes(d) ? 'on' : 'off'}`}
                  aria-pressed={weekdays.length === 0 || weekdays.includes(d)}
                  onClick={() => toggleWeekday(d)}
                >
                  {t(`visit.day.${d}`)}
                </button>
              ))}
              {weekdays.length === 0 && (
                <span className="muted">{t('service.bookings.multi.allDays')}</span>
              )}
            </div>
            <p className="form-hint">{t('service.bookings.multi.hint')}</p>
          </>
        )}

        {(skipped.length > 0 || (series && seriesCount > 0)) && (
          <div className="skipped-days">
            <div className="skipped-head">
              {skipped.length > 0
                ? t('service.bookings.multi.skipped', { count: skipped.length })
                : t('service.bookings.multi.seriesLive', { count: seriesCount })}
              {series && seriesCount > 0 && (
                <button
                  className="ghost"
                  disabled={busy === 'series'}
                  onClick={() => void cancelSeries()}
                >
                  {t('service.bookings.multi.seriesCancel')}
                </button>
              )}
            </div>
            {skipped.length > 0 && (
              <ul>
                {skipped.map((s) => (
                  <li key={s.date}>
                    <strong>{s.date}</strong>{' '}
                    <span className="muted">{t(`visit.day.${s.weekday}`)}</span>{' '}
                    <span className="chip warn">{skipReason[s.reason] ?? s.reason}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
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
                  <Fragment key={b.id}>
                    <div className={`tp-row ${b.status}`}>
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
                        {proposed[b.id] ? (
                          <span className="ok-text">{t('service.transport.proposed')}</span>
                        ) : (
                          transportCase(b, currentUnitByPatient, unitFilter, boot) && (
                            <button
                              className="ghost"
                              title={t('service.transport.hint')}
                              disabled={busy === b.id}
                              onClick={() => void propose(b)}
                            >
                              {t('service.transport.propose')}
                            </button>
                          )
                        )}
                      </span>
                    </div>
                    {proposal?.bookingId === b.id && (
                      <div>
                        <p className="tp-detail">{t('service.transport.hint')}</p>
                        <div className="tp-meta">
                          <strong>{proposal.patientName}</strong>
                          <span className="chip tp-route">
                            {proposal.fromUnitName} <Icon name="chevron-right" size={12} />{' '}
                            {proposal.toUnitName}
                          </span>
                          <MobilityBadge level={proposal.mobility} />
                          <span className="chip">
                            {t('transport.create.when')}: {timeInZone(proposal.scheduledAt, tz)}
                          </span>
                        </div>
                        <div className="tp-actions">
                          <button
                            className="primary"
                            disabled={busy === proposal.bookingId}
                            onClick={() => void confirmProposal()}
                          >
                            {t('common.confirm')}
                          </button>
                          <button
                            className="ghost"
                            disabled={busy === proposal.bookingId}
                            onClick={() => setProposal(null)}
                          >
                            {t('common.cancel')}
                          </button>
                        </div>
                      </div>
                    )}
                  </Fragment>
                ))}
              </div>
            </section>
          ))}
        </div>
      )}
    </>
  );
}
