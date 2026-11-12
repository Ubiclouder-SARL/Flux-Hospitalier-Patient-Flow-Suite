/**
 * The fleet.
 *
 * Seats and runs, side by side, on purpose. The number a transport manager
 * needs is not "how many vehicles" but "how many people can I move at once",
 * and a vehicle with 4 seats and 9 runs today is a different conversation
 * from one with 4 seats and 0.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import type { Bootstrap, VehicleLoad } from '../../types';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function TransportFleetPage({ boot }: Props) {
  const { t } = useTranslation();
  const [vehicles, setVehicles] = useState<VehicleLoad[]>([]);
  const [label, setLabel] = useState('');
  const [kind, setKind] = useState('van');
  const [seats, setSeats] = useState('4');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setVehicles(await api.transports.vehicles());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'transports', () => void load()), () => void load());

  async function create() {
    if (!label.trim()) return;
    setBusy(true);
    try {
      await api.transports.createVehicle({
        label: label.trim(),
        kind,
        seats: Number(seats) || 1,
      });
      setNote(t('transport.fleet.created', { label: label.trim() }));
      setLabel('');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  // Only active vehicles can carry anyone, so their seats do not count toward
  // what the hospital can actually move today.
  const active = vehicles.filter((v) => v.is_active !== false);
  const totalSeats = active.reduce((n, v) => n + v.seats, 0);
  const totalRuns = vehicles.reduce((n, v) => n + v.runs, 0);

  /**
   * Retire a vehicle, or bring it back.
   *
   * The server refuses while the vehicle still carries scheduled runs, and
   * that refusal is the useful part — it names how many runs and says to move
   * them. Swallowing it into a generic failure would leave a fleet manager
   * staring at a button that did nothing.
   */
  async function toggle(v: VehicleLoad) {
    setBusy(true);
    setError(null);
    setNote(null);
    try {
      const res = await api.transports.toggleVehicle(v.id);
      setNote(
        res.is_active
          ? t('transport.fleet.restored', { label: v.label })
          : t('transport.fleet.retired', { label: v.label }),
      );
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
        <h1>{t('transport.fleet.title')}</h1>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="vehicles" />}
      />

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <SummaryStrip
        stats={[
          { value: active.length, label: t('transport.fleet.vehicles') },
          { value: totalSeats, label: t('transport.fleet.totalSeats') },
          { value: totalRuns, label: t('transport.fleet.runsPending') },
        ]}
      />

      <div className="card fleet-form">
        <h2>{t('transport.fleet.addVehicle')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="fv-label">{t('transport.fleet.label')}</label>
            <input
              id="fv-label"
              type="text"
              value={label}
              placeholder={t('transport.fleet.labelPlaceholder')}
              onChange={(e) => setLabel(e.target.value)}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="fv-kind">{t('transport.fleet.kind')}</label>
            <select id="fv-kind" value={kind} onChange={(e) => setKind(e.target.value)}>
              {['van', 'ambulance', 'wheelchair_bus', 'car'].map((k) => (
                <option key={k} value={k}>
                  {t(`transport.vehicleKind.${k}`)}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="fv-seats">{t('transport.fleet.seats')}</label>
            <input
              id="fv-seats"
              type="number"
              min="1"
              value={seats}
              onChange={(e) => setSeats(e.target.value)}
            />
          </div>
          <div className="filter-group fleet-add">
            <button className="primary" disabled={busy || !label.trim()} onClick={() => void create()}>
              {t('transport.fleet.add')}
            </button>
          </div>
        </div>
      </div>

      {vehicles.length === 0 ? (
        <div className="card">
          <div className="empty">{t('transport.fleet.empty')}</div>
        </div>
      ) : (
        <div className="card">
          <h2>{t('transport.fleet.register')}</h2>
          <table>
            <thead>
              <tr>
                <th>{t('transport.fleet.label')}</th>
                <th>{t('transport.fleet.kind')}</th>
                <th>{t('transport.fleet.seats')}</th>
                <th>{t('transport.fleet.runs')}</th>
                <th aria-label={t('common.actions')} />
              </tr>
            </thead>
            <tbody>
              {vehicles.map((v) => (
                <tr
                  key={v.id}
                  className={`${v.runs > 0 ? 'has-orders' : ''}${v.is_active === false ? ' inactive' : ''}`}
                >
                  <td>
                    <Icon name="transport" size={14} /> <strong>{v.label}</strong>
                    {v.is_active === false && (
                      <span className="chip no-menu">{t('transport.fleet.inactive')}</span>
                    )}
                  </td>
                  <td>{t(`transport.vehicleKind.${v.kind}`)}</td>
                  <td className="tp-seats">{v.seats}</td>
                  <td className={v.runs > 0 ? '' : 'muted'}>{v.runs}</td>
                  <td className="row-actions">
                    {/* Retiring is refused while runs are on it, so the button
                        says what it will do rather than looking idle. */}
                    <button
                      className={v.is_active === false ? 'ghost' : 'danger'}
                      disabled={busy}
                      onClick={() => void toggle(v)}
                    >
                      {v.is_active === false
                        ? t('transport.fleet.restore')
                        : t('transport.fleet.retire')}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}
