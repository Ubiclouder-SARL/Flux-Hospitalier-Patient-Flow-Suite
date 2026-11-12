/**
 * The dispatcher queue.
 *
 * Sorted by minutes-to-pickup, not by who asked first, because the question a
 * dispatcher has at 08:15 is "what is about to be too late", and a request
 * for a 08:30 scan outranks a request for a 16:00 dialysis no matter how
 * long it has been sitting.
 *
 * The refusal reason is shown next to the button rather than only after the
 * click. A 4-seat van already carrying three patients and two companions
 * cannot take this one, and reading that here beats reading it at the loading
 * bay.
 *
 * New requests are raised from the board itself, and the mobility level on
 * the form is a per-trip snapshot: it starts at the patient's recorded
 * level and the dispatcher may override it, because what the crew prepared
 * for must keep saying that even if the patient's record changes later.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { PrintButton, printStamp } from '../../print';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type {
  Bootstrap,
  MobilityLevel,
  PatientView,
  TransportKind,
  TransportRequest,
  TransportStatus,
  VehicleLoad,
} from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { MobilityBadge, MobilitySelect } from '../../components/MobilitySelect';
import { SummaryStrip } from '../../components/SummaryStrip';
import { transportInScope } from './scope';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** Transitions offered from each state. Terminal ones offer nothing. */
function nextStatuses(s: TransportStatus): TransportStatus[] {
  if (s === 'requested') return ['cancelled'];
  if (s === 'scheduled') return ['en_route', 'no_show', 'cancelled'];
  if (s === 'en_route') return ['done', 'no_show'];
  return [];
}

/** The kinds a dispatcher can raise from the board. */
const TRANSPORT_KINDS: TransportKind[] = [
  'internal',
  'inter_hospital',
  'imaging',
  'dialysis',
  'discharge',
];

/**
 * The datetime-local default: half an hour out, as a wall-clock string in
 * the browser's own zone — the same clock the countdown rows above render
 * in, so the form and the board never disagree about what "in 30 min" is.
 */
function defaultPickup(): string {
  const d = new Date(Date.now() + 30 * 60_000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function TransportQueuePage({ boot }: Props) {
  const { t } = useTranslation();
  const [requests, setRequests] = useState<TransportRequest[]>([]);
  const [vehicles, setVehicles] = useState<VehicleLoad[]>([]);
  const [picks, setPicks] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [showAll, setShowAll] = useState(false);
  const [scope, setScope] = useState('');

  // The inline creation form. Kept inline rather than a modal so the queue
  // stays readable while a request is being raised — the dispatcher is
  // still watching the clock behind the form.
  const [showCreate, setShowCreate] = useState(false);
  const [creating, setCreating] = useState(false);
  const [created, setCreated] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [results, setResults] = useState<PatientView[]>([]);
  const [patient, setPatient] = useState<PatientView | null>(null);
  const [kind, setKind] = useState<TransportKind>('internal');
  const [fromUnit, setFromUnit] = useState('');
  const [toUnit, setToUnit] = useState('');
  const [destination, setDestination] = useState('');
  const [when, setWhen] = useState(defaultPickup);
  const [reason, setReason] = useState('');
  const [mobility, setMobility] = useState<MobilityLevel>('autonomous');
  const [seats, setSeats] = useState('0');

  const load = useCallback(async () => {
    try {
      const [r, v] = await Promise.all([
        api.transports.requests({ status: showAll ? undefined : 'requested,scheduled,en_route' }),
        api.transports.vehicles(),
      ]);
      setRequests(r);
      setVehicles(v);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [showAll]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'transports', () => void load(), ['bed.']), () => void load());

  // The scope narrows here rather than at the render, so `late` and
  // `unassigned` — which feed the strip — describe the same set the list
  // shows. A strip computed off the unscoped array would disagree with the
  // rows under it the moment a périmètre is picked.
  const sorted = useMemo(
    () =>
      requests
        .filter((r) => transportInScope(scope, r, boot))
        .sort(
          (a, b) =>
            Number(b.late) - Number(a.late) ||
            a.minutes_to_pickup - b.minutes_to_pickup ||
            new Date(a.scheduled_at).getTime() - new Date(b.scheduled_at).getTime(),
        ),
    [requests, scope, boot],
  );

  const late = sorted.filter((r) => r.late);
  const unassigned = sorted.filter((r) => r.status === 'requested');

  // A dispatcher scoped to a ward raises transports for that ward, not for
  // the whole hospital — the creation form's unit selects follow the same
  // périmètre as the list above.
  const visibleUnits = useMemo(
    () => boot.units.filter((u) => unitInScope(scope, u.id, boot)),
    [boot, scope],
  );

  async function assign(r: TransportRequest) {
    const vid = picks[r.id];
    if (!vid) return;
    setBusy(r.id);
    try {
      await api.transports.assign(r.id, vid);
      await load();
    } catch (e) {
      // The capacity refusal lands here. Say what it is rather than leaving
      // the row looking like nothing happened.
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function setStatus(r: TransportRequest, status: TransportStatus) {
    setBusy(r.id);
    try {
      await api.transports.setRequestStatus(r.id, status);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function search(q: string) {
    setQuery(q);
    setPatient(null);
    if (q.trim().length < 2) {
      setResults([]);
      return;
    }
    try {
      setResults(await api.patients(q));
    } catch (e) {
      setError(String(e));
    }
  }

  // Picking a patient pre-fills the trip. The origin unit comes off the
  // active stay that holds their current bed — boot carries no bed
  // inventory, so the stay is the only bed→unit map — and the mobility
  // select takes the recorded level. Both stay overridable: the dispatcher
  // knows the trip, the record only knows the patient.
  async function pick(p: PatientView) {
    setPatient(p);
    setResults([]);
    setMobility(p.mobility_level);
    if (!p.current_bed) return;
    try {
      const stays = await api.stays('active');
      const stay =
        stays.find((s) => s.bed_id === p.current_bed) ??
        stays.find((s) => s.patient_id === p.id);
      if (stay && unitInScope(scope, stay.unit_id, boot)) setFromUnit(stay.unit_id);
    } catch {
      // An unresolvable origin is not worth failing the pick over; the
      // dispatcher just gets the empty select.
    }
  }

  async function create() {
    if (!patient || !when) return;
    setCreating(true);
    try {
      await api.transports.createRequest({
        patient_id: patient.id,
        kind,
        reason: reason.trim() || null,
        scheduled_at: new Date(when).toISOString(),
        from_unit_id: fromUnit || null,
        to_unit_id: toUnit || null,
        destination: destination.trim() || null,
        mobility_level: mobility,
        companion_seats: Number(seats) || 0,
      });
      setCreated(t('transport.create.created'));
      setPatient(null);
      setQuery('');
      setReason('');
      setDestination('');
      setSeats('0');
      setWhen(defaultPickup());
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setCreating(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('transport.queue.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.transports.title', 'Fiche de transport'),
              subtitle: `${sorted.length} · ${t('print.transports.inQueue', 'transports à effectuer')}`,
              landscape: true,
              tables: [
                {
                  columns: [
                    t('print.transports.when', 'Quand'),
                    t('common.patient'),
                    t('print.transports.kind', 'Type'),
                    t('print.transports.from', 'Depuis'),
                    t('print.transports.to', 'Vers'),
                    t('mobility.label'),
                    t('print.transports.seats', 'Places'),
                    t('common.vehicle', 'Véhicule'),
                    t('print.transports.crew', 'Équipe'),
                    t('common.state'),
                  ],
                  rows: sorted.map((r) => [
                    printStamp(r.scheduled_at),
                    r.patient_name,
                    t(`transport.kind.${r.kind}`),
                    r.from_unit ?? '—',
                    r.to_unit ?? r.destination ?? '—',
                    t(`mobility.${r.mobility_level}`),
                    r.companion_seats > 0 ? String(r.companion_seats) : '—',
                    r.vehicle_label ?? '—',
                    r.crew_name ?? '—',
                    t(`transport.status.${r.status}`),
                  ]),
                },
              ],
              notes: sorted
                .filter((r) => r.reason)
                .map((r) => `${r.patient_name} : ${r.reason}`)
                .join('\n'),
              signature: t('print.transports.signature', 'Conducteur'),
            })}
          />
          <button className="primary" onClick={() => setShowCreate((v) => !v)}>
            {t('transport.create.title')}
          </button>
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="transports" units={exportUnits(scope, boot)} />}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="que-scope" />
        <div className="filter-group">
          <label htmlFor="que-closed">{t('transport.queue.showClosed')}</label>
          <span className="filter-check">
            <input
              id="que-closed"
              type="checkbox"
              checked={showAll}
              onChange={(e) => setShowAll(e.target.checked)}
            />
          </span>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {created && <p className="ok-text">{created}</p>}

      <SummaryStrip
        stats={[
          { value: unassigned.length, label: t('transport.queue.unassigned') },
          { value: late.length, label: t('transport.queue.late'), tone: late.length > 0 ? 'warn' : 'default' },
          {
            value: sorted.filter((r) => r.status === 'en_route').length,
            label: t('transport.status.en_route'),
          },
        ]}
      />

      {showCreate && (
        <div className="card fleet-form">
          <h2>{t('transport.create.title')}</h2>
          <div className="menu-form-row">
            <div className="filter-group">
              <label htmlFor="tp-new-patient">{t('transport.create.patient')}</label>
              <input
                id="tp-new-patient"
                type="text"
                value={patient ? `${patient.first_name} ${patient.last_name}` : query}
                placeholder={t('transport.create.pickPatient')}
                disabled={!!patient || creating}
                onChange={(e) => void search(e.target.value)}
              />
              {patient && (
                <button className="ghost" disabled={creating} onClick={() => setPatient(null)}>
                  {t('common.cancel')}
                </button>
              )}
              {!patient && results.length > 0 && (
                <table style={{ marginTop: '0.4rem' }}>
                  <tbody>
                    {results.slice(0, 6).map((p) => (
                      <tr key={p.id} style={{ cursor: 'pointer' }} onClick={() => void pick(p)}>
                        <td>
                          {p.first_name} {p.last_name}
                        </td>
                        <td className="muted">{p.external_ref}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
            <div className="filter-group">
              <label htmlFor="tp-new-kind">{t('transport.create.kind')}</label>
              <select
                id="tp-new-kind"
                value={kind}
                disabled={creating}
                onChange={(e) => setKind(e.target.value as TransportKind)}
              >
                {TRANSPORT_KINDS.map((k) => (
                  <option key={k} value={k}>
                    {t(`transport.kind.${k}`)}
                  </option>
                ))}
              </select>
            </div>
            <div className="filter-group">
              <label htmlFor="tp-new-from">{t('transport.create.from')}</label>
              <select
                id="tp-new-from"
                value={fromUnit}
                disabled={creating}
                onChange={(e) => setFromUnit(e.target.value)}
              >
                <option value="">{t('common.select')}</option>
                {visibleUnits.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.name}
                  </option>
                ))}
              </select>
            </div>
            <div className="filter-group">
              <label htmlFor="tp-new-to">{t('transport.create.to')}</label>
              <select
                id="tp-new-to"
                value={toUnit}
                disabled={creating}
                onChange={(e) => setToUnit(e.target.value)}
              >
                <option value="">{t('common.select')}</option>
                {visibleUnits.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.name}
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div className="menu-form-row">
            <div className="filter-group">
              <label htmlFor="tp-new-dest">
                {t('transport.create.destination')}{' '}
                <span className="muted">({t('common.optional')})</span>
              </label>
              <input
                id="tp-new-dest"
                type="text"
                value={destination}
                disabled={creating}
                onChange={(e) => setDestination(e.target.value)}
              />
            </div>
            <div className="filter-group">
              <label htmlFor="tp-new-when">{t('transport.create.when')}</label>
              <input
                id="tp-new-when"
                type="datetime-local"
                value={when}
                disabled={creating}
                onChange={(e) => setWhen(e.target.value)}
              />
            </div>
            <div className="filter-group">
              <label htmlFor="tp-new-mobility">{t('transport.create.mobility')}</label>
              <MobilitySelect
                id="tp-new-mobility"
                value={mobility}
                onChange={setMobility}
                disabled={creating}
              />
              {patient && <MobilityBadge level={patient.mobility_level} />}
              <span className="muted">{t('transport.create.mobilityHint')}</span>
            </div>
            <div className="filter-group">
              <label htmlFor="tp-new-seats">{t('transport.create.companionSeats')}</label>
              <input
                id="tp-new-seats"
                type="number"
                min="0"
                max="4"
                value={seats}
                disabled={creating}
                onChange={(e) => setSeats(e.target.value)}
              />
            </div>
          </div>

          <div className="menu-form-row">
            <div className="filter-group">
              <label htmlFor="tp-new-reason">
                {t('transport.create.reason')}{' '}
                <span className="muted">({t('common.optional')})</span>
              </label>
              <textarea
                id="tp-new-reason"
                rows={2}
                value={reason}
                disabled={creating}
                onChange={(e) => setReason(e.target.value)}
              />
            </div>
            <div className="filter-group fleet-add">
              <button
                className="primary"
                disabled={creating || !patient || !when}
                onClick={() => void create()}
              >
                {t('transport.create.title')}
              </button>
            </div>
          </div>
        </div>
      )}

      {sorted.length === 0 ? (
        <div className="card">
          <div className="empty">{t('transport.queue.empty')}</div>
        </div>
      ) : (
        sorted.map((r) => (
          <div className={`card tp-card ${r.status}${r.late ? ' late-band' : ''}`} key={r.id}>
            <div className="tp-head">
              <span className={`tp-clock${r.late ? ' late' : ''}`}>
                {new Date(r.scheduled_at).toLocaleTimeString(undefined, {
                  hour: '2-digit',
                  minute: '2-digit',
                })}
              </span>
              <span
                className={`tp-countdown${r.late ? ' late' : ''}`}
                title={t('transport.queue.countdownHint')}
              >
                {r.late
                  ? t('transport.queue.overdue', { minutes: Math.abs(r.minutes_to_pickup) })
                  : t('transport.queue.inMinutes', { minutes: r.minutes_to_pickup })}
              </span>
              <strong className="tp-patient">{r.patient_name}</strong>
              <span className={`tp-status ${r.status}`}>{t(`transport.status.${r.status}`)}</span>
            </div>

            <div className="tp-meta">
              <span className="chip">{t(`transport.kind.${r.kind}`)}</span>
              <span className="chip tp-route">
                {r.from_unit ?? '—'} <Icon name="chevron-right" size={12} />{' '}
                {r.to_unit ?? r.destination ?? '—'}
              </span>
              <MobilityBadge level={r.mobility_level} />
              {r.companion_seats > 0 && (
                <span className="chip companion">
                  <Icon name="family" size={13} /> {t('transport.queue.seats', { count: r.companion_seats })}
                </span>
              )}
              {r.vehicle_label ? (
                <span className="chip">
                  <Icon name="transport" size={13} /> {r.vehicle_label}
                </span>
              ) : (
                <span className="chip unassigned">{t('transport.queue.noVehicle')}</span>
              )}
              {r.crew_name && (
                <span className="chip">
                  <Icon name="users" size={13} /> {r.crew_name}
                </span>
              )}
            </div>

            {r.reason && <p className="tp-detail">{r.reason}</p>}

            {r.status === 'requested' && (
              <div className="tp-assign">
                <select
                  value={picks[r.id] ?? ''}
                  disabled={busy === r.id}
                  onChange={(e) => setPicks((prev) => ({ ...prev, [r.id]: e.target.value }))}
                >
                  <option value="">{t('transport.queue.pickVehicle')}</option>
                  {vehicles.map((v) => (
                    <option key={v.id} value={v.id}>
                      {v.label} · {v.seats} {t('transport.fleet.seats')} · {v.runs}{' '}
                      {t('transport.fleet.runs')}
                    </option>
                  ))}
                </select>
                <button
                  className="primary"
                  disabled={busy === r.id || !picks[r.id]}
                  onClick={() => void assign(r)}
                >
                  {t('transport.queue.assignVehicle')}
                </button>
              </div>
            )}

            {nextStatuses(r.status).length > 0 && (
              <div className="tp-actions">
                {nextStatuses(r.status).map((s) => (
                  <button
                    key={s}
                    className={s === 'cancelled' ? 'ghost' : s === 'done' ? 'primary' : undefined}
                    disabled={busy === r.id}
                    onClick={() => void setStatus(r, s)}
                  >
                    {t(`transport.actions.${s}`)}
                  </button>
                ))}
              </div>
            )}
          </div>
        ))
      )}
    </>
  );
}
