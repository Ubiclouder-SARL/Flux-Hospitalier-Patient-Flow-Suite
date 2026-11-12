/**
 * The reception desk's visit log.
 *
 * Two questions, answered on one screen: who is inside, and who is expected.
 * The unit open/closed strip sits above both because it changes what the
 * desk can say yes to — an arrival at a closed unit is refused by the
 * server, and finding that out after typing the name is worse than knowing
 * before you pick up the phone.
 *
 * The refusal is not a dead end. A dying patient's family does not wait for
 * 14:00, so the desk can wave the hours through — but only by ticking a
 * box that says so, on that row, after being told. An override nobody had
 * to think about is not an override, it is a habit.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { PrintButton } from '../../print';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { StayPicker } from '../../components/StayPicker';
import { useBedIndex } from '../../hooks/useBedIndex';
import { timeInZone } from '../../hospitalTime';
import type { Bootstrap, Lobby, StayView, Visit } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function VisitLobbyPage({ boot }: Props) {
  const { t } = useTranslation();
  const tz = boot.hospital?.timezone;
  const [lobby, setLobby] = useState<Lobby | null>(null);
  const [stays, setStays] = useState<StayView[]>([]);
  const [unitFilter, setUnitFilter] = useState('');
  const [showClosed, setShowClosed] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  /** Rows where the desk has chosen to wave the visiting hours through. */
  const [overridden, setOverridden] = useState<Record<string, boolean>>({});

  const [visitorName, setVisitorName] = useState('');
  const [relation, setRelation] = useState('');
  const [partySize, setPartySize] = useState('1');
  const [stayId, setStayId] = useState('');

  // Bed and unit labels are what disambiguate two patients with the same name
  // at the desk, so the picker needs them, not just the name.
  const { label: bedLabel, unitName } = useBedIndex();

  const load = useCallback(async () => {
    try {
      const [l, s] = await Promise.all([api.visites.lobby(), api.stays()]);
      setLobby(l);
      setStays(s.filter((x) => x.status === 'active'));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'visites', () => void load(), ['bed.', 'stay.']), () => void load());

  const byFilter = useCallback(
    (v: Visit) => unitInScope(unitFilter, v.unit_id, boot),
    [unitFilter, boot],
  );

  const present = useMemo(
    () => (lobby?.present ?? []).filter(byFilter).sort((a, b) => b.minutes_present - a.minutes_present),
    [lobby, byFilter],
  );
  const expected = useMemo(() => (lobby?.expected ?? []).filter(byFilter), [lobby, byFilter]);

  const openUnits = useMemo(() => lobby?.units.filter((u) => u.open) ?? [], [lobby]);
  const totalInside = present.reduce((n, v) => n + v.party_size, 0);

  async function arrive(v: Visit) {
    setBusy(v.id);
    try {
      const r = await api.visites.arrive(v.id, !!overridden[v.id]);
      setNote(t('visit.lobby.badgeIssued', { visitor: v.visitor_name, badge: r.badge_code }));
      setOverridden((o) => ({ ...o, [v.id]: false }));
      await load();
    } catch (e) {
      // Keep the refusal next to the button rather than at the top of the
      // page: the desk is looking at the row, not at the header.
      setError(`${v.visitor_name} — ${String(e).replace(/^Error:\s*/, '')}`);
    } finally {
      setBusy(null);
    }
  }

  async function depart(v: Visit) {
    setBusy(v.id);
    try {
      await api.visites.depart(v.id);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function cancel(v: Visit) {
    setBusy(v.id);
    try {
      await api.visites.cancel(v.id);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function create() {
    if (!visitorName.trim() || !stayId) return;
    const stay = stays.find((s) => s.id === stayId);
    if (!stay) return;
    setBusy('new');
    try {
      await api.visites.createVisit({
        patient_id: stay.patient_id,
        stay_id: stay.id,
        visitor_name: visitorName.trim(),
        visitor_relation: relation.trim() || null,
        party_size: Number(partySize) || 1,
        unit_id: stay.unit_id,
      });
      setNote(t('visit.lobby.registered', { visitor: visitorName.trim(), patient: stay.patient_name }));
      setVisitorName('');
      setRelation('');
      setPartySize('1');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('visit.lobby.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.visits.roster', 'Registre des visiteurs présents'),
              subtitle: `${t('visit.lobby.partyCount', { count: present.length })}`,
              tables: [
                {
                  columns: [
                    t('print.visits.entered', 'Entrée'),
                    t('print.visits.visitor', 'Visiteur'),
                    t('print.visits.relation', 'Lien'),
                    t('common.patient'),
                    t('common.unit'),
                    t('print.visits.badge', 'Badge'),
                    t('print.visits.time', 'Présence'),
                  ],
                  rows: present.map((v) => [
                    v.arrived_at ? timeInZone(v.arrived_at, tz) : '—',
                    v.visitor_name,
                    v.visitor_relation ?? '—',
                    v.patient_name,
                    [v.unit_name, v.room_label].filter(Boolean).join(' · ') || '—',
                    v.badge_code ?? '—',
                    t('visit.lobby.minutesInside', { minutes: v.minutes_present }),
                  ]),
                },
              ],
              signature: t('print.visits.signature', 'Accueil'),
            })}
          />
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="visits" units={exportUnits(unitFilter, boot)} />}
      >
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="lob-scope" />
        <div className="filter-group">
          <label htmlFor="lob-departed">{t('visit.lobby.showDeparted')}</label>
          <span className="filter-check">
            <input
              id="lob-departed"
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
          { value: totalInside, label: t('visit.lobby.inside') },
          { value: present.length, label: t('visit.lobby.partiesInside') },
          { value: expected.length, label: t('visit.lobby.expected') },
          {
            value: openUnits.length,
            suffix: `/ ${lobby?.units.length ?? 0}`,
            label: t('visit.lobby.unitsOpen'),
            tone: openUnits.length === 0 ? 'warn' : 'default',
          },
        ]}
      />

      {/* The doors. A receptionist who knows which wards are open before the
          phone rings answers differently. */}
      <div className="card">
        <h2>{t('visit.lobby.doorStatus')}</h2>
        <div className="door-grid">
          {(lobby?.units ?? []).map((u) => (
            <div key={u.unit_id} className={`door-tile${u.open ? ' open' : ' closed'}`}>
              <div className="door-name">{u.name}</div>
              <div className="door-state">{u.open ? t('visit.open') : t('visit.closed')}</div>
              <div className="door-count">
                {t('visit.lobby.insideCount', { count: u.visitors_inside })}
              </div>
            </div>
          ))}
        </div>
      </div>

      <div className="card visit-form">
        <h2>{t('visit.lobby.registerVisit')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="vs-name">{t('visit.lobby.visitorName')}</label>
            <input
              id="vs-name"
              type="text"
              value={visitorName}
              placeholder={t('visit.lobby.visitorNamePlaceholder')}
              onChange={(e) => setVisitorName(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="vs-rel">{t('visit.lobby.relation')}</label>
            <input
              id="vs-rel"
              type="text"
              value={relation}
              placeholder={t('visit.lobby.relationPlaceholder')}
              onChange={(e) => setRelation(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="vs-party">{t('visit.lobby.partySize')}</label>
            <input
              id="vs-party"
              type="number"
              min="1"
              value={partySize}
              onChange={(e) => setPartySize(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="vs-stay">{t('visit.lobby.patient')}</label>
            <StayPicker
              id="vs-stay"
              stays={stays}
              bedLabel={bedLabel}
              unitName={unitName}
              value={stayId}
              onChange={setStayId}
              placeholder={t('stayPicker.placeholder')}
            />
          </div>
          <div className="filter-group fleet-add">
            <button
              className="primary"
              disabled={busy === 'new' || !visitorName.trim() || !stayId}
              onClick={() => void create()}
            >
              {t('visit.lobby.register')}
            </button>
          </div>
        </div>
      </div>

      <section className="visit-section">
        <div className="visit-section-head">
          <h2>{t('visit.lobby.insideNow')}</h2>
          <span className="tally">{t('visit.lobby.partyCount', { count: present.length })}</span>
        </div>
        {present.length === 0 ? (
          <div className="card">
            <div className="empty">{t('visit.lobby.noneInside')}</div>
          </div>
        ) : (
          <div className="card">
            {present.map((v) => (
              <div className="visit-row present" key={v.id}>
                <span className="visit-time present-time">
                  {v.arrived_at ? timeInZone(v.arrived_at, tz) : '—'}
                </span>
                <span className="visit-visitor">{v.visitor_name}</span>
                {v.visitor_relation && <span className="chip">{v.visitor_relation}</span>}
                {v.party_size > 1 && (
                  <span className="chip companion">
                    <Icon name="family" size={13} /> {v.party_size}
                  </span>
                )}
                <span className="chip badge">{v.badge_code}</span>
                <span className="visit-patient">
                  {v.patient_name}
                  <span className="muted"> · {[v.unit_name, v.room_label].filter(Boolean).join(' · ')}</span>
                </span>
                <span className={`visit-duration${v.minutes_present > 120 ? ' long' : ''}`}>
                  {t('visit.lobby.minutesInside', { minutes: v.minutes_present })}
                </span>
                <span className="svc-actions">
                  <PrintButton
                    label={t('print.visits.badgeButton', 'Badge')}
                    doc={() => ({
                      kind: 'badge',
                      title: v.visitor_name,
                      subtitle:
                        v.party_size > 1
                          ? t('visit.lobby.partyCount', { count: v.party_size })
                          : v.visitor_relation ?? '',
                      fields: [
                        {
                          label: t('print.visits.visiting', 'Visite'),
                          value: v.patient_name,
                          strong: true,
                        },
                        {
                          label: t('print.visits.where', 'Se trouve'),
                          value: [v.unit_name, v.room_label].filter(Boolean).join(' · ') || '—',
                        },
                        { label: t('print.visits.badge', 'Badge'), value: v.badge_code ?? '—' },
                        {
                          label: t('print.visits.entered', 'Entrée'),
                          value: v.arrived_at ? timeInZone(v.arrived_at, tz) : '—',
                        },
                      ],
                    })}
                  />
                  <button className="primary" disabled={busy === v.id} onClick={() => void depart(v)}>
                    {t('visit.actions.depart')}
                  </button>
                </span>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="visit-section">
        <div className="visit-section-head">
          <h2>{t('visit.lobby.expectedToday')}</h2>
          <span className="tally">{t('visit.lobby.partyCount', { count: expected.length })}</span>
        </div>
        {expected.length === 0 ? (
          <div className="card">
            <div className="empty">{t('visit.lobby.noneExpected')}</div>
          </div>
        ) : (
          <div className="card">
            {expected.map((v) => (
              <div className="visit-row expected" key={v.id}>
                <span className="visit-time">
                  {v.scheduled_at ? timeInZone(v.scheduled_at, tz) : '—'}
                </span>
                <span className="visit-visitor">{v.visitor_name}</span>
                {v.visitor_relation && <span className="chip">{v.visitor_relation}</span>}
                {v.party_size > 1 && (
                  <span className="chip companion">
                    <Icon name="family" size={13} /> {v.party_size}
                  </span>
                )}
                <span className="visit-patient">
                  {v.patient_name}
                  <span className="muted"> · {[v.unit_name, v.room_label].filter(Boolean).join(' · ')}</span>
                </span>
                <span className="svc-actions">
                  <label className="inline-check override-check">
                    <input
                      type="checkbox"
                      checked={!!overridden[v.id]}
                      onChange={(e) =>
                        setOverridden((o) => ({ ...o, [v.id]: e.target.checked }))
                      }
                    />{' '}
                    {t('visit.lobby.overrideHours')}
                  </label>
                  <button
                    className="primary"
                    disabled={busy === v.id}
                    onClick={() => void arrive(v)}
                  >
                    {t('visit.actions.arrive')}
                  </button>
                  <button className="ghost" disabled={busy === v.id} onClick={() => void cancel(v)}>
                    {t('visit.actions.cancel')}
                  </button>
                </span>
              </div>
            ))}
          </div>
        )}
      </section>

      {showClosed && (
        <section className="visit-section">
          <div className="visit-section-head">
            <h2>{t('visit.lobby.closedVisits')}</h2>
          </div>
          <ClosedVisits unitFilter={unitFilter} boot={boot} />
        </section>
      )}
    </>
  );
}

/** Departed and cancelled visits, for the logbook trail. */
function ClosedVisits({ unitFilter, boot }: { unitFilter: string; boot: Bootstrap }) {
  const { t } = useTranslation();
  const [rows, setRows] = useState<Visit[]>([]);

  useEffect(() => {
    void api.visites
      .visits({ status: 'departed,cancelled' })
      .then((r) => setRows(r.filter((v) => unitInScope(unitFilter, v.unit_id, boot))))
      .catch(() => setRows([]));
  }, [unitFilter, boot]);

  if (rows.length === 0) {
    return (
      <div className="card">
        <div className="empty">{t('visit.lobby.noneClosed')}</div>
      </div>
    );
  }

  return (
    <div className="card">
      {rows.map((v) => (
        <div className={`visit-row closed ${v.status}`} key={v.id}>
          <span className="visit-visitor">{v.visitor_name}</span>
          <span className="visit-patient">{v.patient_name}</span>
          <span className={`visit-status ${v.status}`}>{t(`visit.status.${v.status}`)}</span>
        </div>
      ))}
    </div>
  );
}
