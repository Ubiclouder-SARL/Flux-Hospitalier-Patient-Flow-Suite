/**
 * The rental / prêt register — custody, not money.
 *
 * Three questions, in the order they cost the hospital:
 *
 *  1. Is this patient leaving with something of ours still in the room?
 *  2. Who has what, and when was it due back?
 *  3. Is there a free unit to lend right now?
 *
 * The discharge-pending block sits at the top because it is the one that pays
 * for the module. An unrecovered TV costs more than the software it took to
 * track it, and the ward only learns about it at checkout if this screen
 * exists.
 *
 * Rates, deposits and the finance export are deliberately absent: they are a
 * decision on top of a working custody cycle, not a precondition for one.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { StayPicker } from '../../components/StayPicker';
import { useBedIndex } from '../../hooks/useBedIndex';
import type { Bootstrap, PoolLine, ServiceLoan, StayView } from '../../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function ServiceRentalsPage({ boot }: Props) {
  const { t } = useTranslation();
  const [loans, setLoans] = useState<ServiceLoan[]>([]);
  const [pending, setPending] = useState<ServiceLoan[]>([]);
  const [pool, setPool] = useState<PoolLine[]>([]);
  const [stays, setStays] = useState<StayView[]>([]);
  const [stateFilter, setStateFilter] = useState('out');
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const [assetId, setAssetId] = useState('');
  const [stayId, setStayId] = useState('');
  const [dueDays, setDueDays] = useState('14');

  // Bed and unit labels are what disambiguate two patients with the same name
  // at a desk, so the picker needs them, not just the name.
  const { label: bedLabel, unitName } = useBedIndex();

  const load = useCallback(async () => {
    try {
      const [l, p, pl, s] = await Promise.all([
        api.services.loans({ state: stateFilter || undefined }),
        api.services.pendingDischarge(),
        api.services.pool(),
        api.stays(),
      ]);
      setLoans(l);
      setPending(p);
      setPool(pl);
      setStays(s.filter((x) => x.status === 'active'));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [stateFilter]);

  useEffect(() => {
    void load();
  }, [load]);

  // The lendable set comes from the pool, not from the asset register: the
  // services desk holds the services grant, not the Matériel one, and it
  // should not need the whole maintenance surface to hand out a fridge.
  const assets = useMemo(
    () => pool.flatMap((p) => p.units.map((u) => ({ id: u.id, label: u.label, kind: p.kind }))),
    [pool],
  );

  useLive(liveMatcher(boot, 'services', () => void load(), ['bed.', 'stay.']), () => void load());

  const overdue = useMemo(() => loans.filter((l) => l.state === 'overdue'), [loans]);

  async function lend() {
    if (!assetId || !stayId) return;
    const stay = stays.find((s) => s.id === stayId);
    if (!stay) return;
    setBusy('new');
    try {
      const due = new Date();
      due.setDate(due.getDate() + (Number(dueDays) || 14));
      await api.services.lend({
        asset_id: assetId,
        patient_id: stay.patient_id,
        stay_id: stay.id,
        due_at: due.toISOString(),
      });
      const a = assets.find((x) => x.id === assetId);
      setNote(t('service.rentals.lent', { item: a?.label ?? '', patient: stay.patient_name }));
      setAssetId('');
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  async function ret(l: ServiceLoan) {
    setBusy(l.id);
    try {
      await api.services.returnLoan(l.id);
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const totalFree = pool.reduce((n, p) => n + p.free, 0);
  const totalOut = pool.reduce((n, p) => n + p.out, 0);

  return (
    <>
      <div className="page-head">
        <h1>{t('service.rentals.title')}</h1>
        <div className="controls">
          <select value={stateFilter} onChange={(e) => setStateFilter(e.target.value)}>
            <option value="">{t('service.rentals.allStates')}</option>
            {['out', 'due', 'overdue', 'returned'].map((s) => (
              <option key={s} value={s}>
                {t(`service.loanState.${s}`)}
              </option>
            ))}
          </select>
          <button onClick={() => void load()}>{t('common.retry')}</button>
        </div>
      </div>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <div className="meal-summary">
        <span className={`meal-stat${pending.length > 0 ? ' warn' : ''}`}>
          <b>{pending.length}</b> {t('service.rentals.pendingDischarge')}
        </span>
        <span className={`meal-stat${overdue.length > 0 ? ' warn' : ''}`}>
          <b>{overdue.length}</b> {t('service.rentals.overdue')}
        </span>
        <span className="meal-stat">
          <b>{totalOut}</b> {t('service.rentals.out')}
        </span>
        <span className="meal-stat">
          <b>{totalFree}</b> {t('service.rentals.free')}
        </span>
      </div>

      {/* The block that pays for the module. */}
      {pending.length > 0 && (
        <div className="card discharge-card">
          <h2>
            <Icon name="warn" size={16} /> {t('service.rentals.dischargeTitle')}
          </h2>
          <p className="muted discharge-hint">{t('service.rentals.dischargeHint')}</p>
          <table>
            <thead>
              <tr>
                <th>{t('service.rentals.patient')}</th>
                <th>{t('service.rentals.where')}</th>
                <th>{t('service.rentals.item')}</th>
                <th>{t('service.rentals.since')}</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {pending.map((l) => (
                <tr key={l.id} className="has-orders">
                  <td>
                    <strong>{l.patient_name}</strong>
                  </td>
                  <td className="muted">
                    {[l.unit_name, l.room_label].filter(Boolean).join(' · ') || '—'}
                  </td>
                  <td>
                    {l.asset_label}{' '}
                    <span className="chip">
                      {t(`service.rentals.poolKind.${l.asset_kind}`, { defaultValue: l.asset_kind })}
                    </span>
                  </td>
                  <td className="muted">
                    {new Date(l.lent_at).toLocaleDateString()}
                    {l.days_overdue > 0 && (
                      <span className="chip overdue">
                        {t('service.rentals.daysOver', { days: l.days_overdue })}
                      </span>
                    )}
                  </td>
                  <td className="svc-actions">
                    <button
                      className="primary"
                      disabled={busy === l.id}
                      onClick={() => void ret(l)}
                    >
                      {t('service.rentals.markReturned')}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <div className="card rental-form">
        <h2>{t('service.rentals.lendItem')}</h2>
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor="ln-asset">{t('service.rentals.item')}</label>
            <select id="ln-asset" value={assetId} onChange={(e) => setAssetId(e.target.value)}>
              <option value="">{t('common.select')}</option>
              {assets.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.label} · {t(`service.rentals.poolKind.${a.kind}`, { defaultValue: a.kind })}
                </option>
              ))}
            </select>
          </div>
          <div className="filter-group">
            <label htmlFor="ln-stay">{t('service.rentals.patient')}</label>
            <StayPicker
              id="ln-stay"
              stays={stays}
              bedLabel={bedLabel}
              unitName={unitName}
              value={stayId}
              onChange={setStayId}
            />
          </div>
          <div className="filter-group">
            <label htmlFor="ln-due">{t('service.rentals.dueDays')}</label>
            <input
              id="ln-due"
              type="number"
              min="1"
              value={dueDays}
              onChange={(e) => setDueDays(e.target.value)}
            />
          </div>
          <div className="filter-group fleet-add">
            <button
              className="primary"
              disabled={busy === 'new' || !assetId || !stayId}
              onClick={() => void lend()}
            >
              {t('service.rentals.lend')}
            </button>
          </div>
        </div>
      </div>

      {pool.length > 0 && (
        <div className="card">
          <h2>{t('service.rentals.poolTitle')}</h2>
          <div className="pool-grid">
            {pool.map((p) => (
              <div className={`pool-line${p.free > 0 ? ' has-free' : ' sold-out'}`} key={p.kind}>
                <div className="pool-kind">
                  {t(`service.rentals.poolKind.${p.kind}`, { defaultValue: p.kind })}
                </div>
                <div className="pool-free">{p.free}</div>
                <div className="pool-split">
                  {t('service.rentals.poolSplit', { out: p.out, down: p.down })}
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {loans.length === 0 ? (
        <div className="card">
          <div className="empty">{t('service.rentals.empty')}</div>
        </div>
      ) : (
        <div className="card">
          <h2>{t('service.rentals.register')}</h2>
          <table>
            <thead>
              <tr>
                <th>{t('service.rentals.item')}</th>
                <th>{t('service.rentals.patient')}</th>
                <th>{t('service.rentals.where')}</th>
                <th>{t('service.rentals.state')}</th>
                <th>{t('service.rentals.due')}</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              {loans.map((l) => (
                <tr key={l.id} className={l.state === 'overdue' ? 'has-orders' : undefined}>
                  <td>
                    <Icon name="asset" size={14} /> <strong>{l.asset_label}</strong>
                  </td>
                  <td>{l.patient_name}</td>
                  <td className="muted">
                    {[l.unit_name, l.room_label].filter(Boolean).join(' · ') || '—'}
                  </td>
                  <td>
                    <span className={`meal-status ${l.state}`}>
                      {t(`service.loanState.${l.state}`)}
                    </span>
                    {l.days_overdue > 0 && (
                      <span className="chip overdue">
                        {t('service.rentals.daysOver', { days: l.days_overdue })}
                      </span>
                    )}
                  </td>
                  <td className="muted">
                    {l.due_at ? new Date(l.due_at).toLocaleDateString() : '—'}
                  </td>
                  <td className="svc-actions">
                    {l.state !== 'returned' && (
                      <button
                        className="primary"
                        disabled={busy === l.id}
                        onClick={() => void ret(l)}
                      >
                        {t('service.rentals.markReturned')}
                      </button>
                    )}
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
