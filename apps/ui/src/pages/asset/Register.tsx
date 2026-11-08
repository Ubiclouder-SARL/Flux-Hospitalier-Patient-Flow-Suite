/**
 * The asset register.
 *
 * One row per physical thing. The column that earns its place here is
 * `location`: for a bed-asset it is resolved *through* the bed rather than
 * stored on the asset, so relocating a bed can never leave the register
 * claiming the kit is somewhere it stopped being weeks ago.
 *
 * `open_orders` is shown inline because the question someone asks of any asset
 * is "can I have it", and an asset with an open corrective order is not a
 * "yes" regardless of what its status column says.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope } from '../../components/ScopePicker';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Asset, Bootstrap } from '../../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function AssetRegisterPage({ boot }: Props) {
  const { t } = useTranslation();
  const [assets, setAssets] = useState<Asset[]>([]);
  const [kind, setKind] = useState('');
  const [status, setStatus] = useState('');
  const [search, setSearch] = useState('');
  const [rentableOnly, setRentableOnly] = useState(false);
  const [scope, setScope] = useState('');
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      setAssets(
        await api.materiel.assets({
          kind: kind || undefined,
          status: status || undefined,
          q: search || undefined,
          rentable: rentableOnly || undefined,
          limit: 300,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [kind, status, search, rentableOnly]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'materiel', () => void load()), () => void load());

  const kinds = useMemo(() => {
    const s = new Set(assets.map((a) => a.kind));
    return [...s].sort();
  }, [assets]);

  // The périmètre narrows the register by place. The server has already cut
  // the list down to what this user may see; this cuts within that, on the
  // unit each row resolves through its bed.
  const visible = useMemo(
    () => assets.filter((a) => unitInScope(scope, a.unit_id, boot)),
    [assets, scope, boot],
  );

  const counts = useMemo(() => {
    const c = { in_service: 0, maintenance: 0, withOrders: 0 };
    for (const a of visible) {
      if (a.status === 'in_service') c.in_service += 1;
      else if (a.status === 'maintenance') c.maintenance += 1;
      if (a.open_orders > 0) c.withOrders += 1;
    }
    return c;
  }, [visible]);

  return (
    <>
      <div className="page-head">
        <h1>{t('asset.register.title')}</h1>
      </div>

      {error && <p className="error-text">{error}</p>}

      <FilterBar onRefresh={() => void load()}>
        <div className="filter-group search-group">
          <label htmlFor="asset-q">{t('common.search')}</label>
          <input
            id="asset-q"
            value={search}
            placeholder={t('asset.register.searchPlaceholder')}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="asset-kind">{t('asset.register.kind')}</label>
          <select id="asset-kind" value={kind} onChange={(e) => setKind(e.target.value)}>
            <option value="">{t('common.all')}</option>
            {kinds.map((k) => (
              <option key={k} value={k}>
                {k}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="asset-status">{t('asset.register.status')}</label>
          <select id="asset-status" value={status} onChange={(e) => setStatus(e.target.value)}>
            <option value="">{t('common.all')}</option>
            {['in_service', 'maintenance', 'retired'].map((s) => (
              <option key={s} value={s}>
                {t(`asset.assetStatus.${s}`)}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label>
            <input
              type="checkbox"
              checked={rentableOnly}
              onChange={(e) => setRentableOnly(e.target.checked)}
            />{' '}
            {t('asset.register.rentableOnly')}
          </label>
        </div>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="reg-scope" />
      </FilterBar>

      <SummaryStrip
        stats={[
          { value: counts.in_service, label: t('asset.assetStatus.in_service') },
          { value: counts.maintenance, label: t('asset.assetStatus.maintenance') },
          {
            value: counts.withOrders,
            label: t('asset.register.openOrders'),
            tone: counts.withOrders > 0 ? 'warn' : 'default',
          },
        ]}
      />

      <div className="card">
        <h2>
          {t('asset.register.count', { count: visible.length })}
          {counts.withOrders > 0 && (
            <span className="muted">
              {' '}
              · {t('asset.register.withOpenOrders', { count: counts.withOrders })}
            </span>
          )}
        </h2>
        {visible.length === 0 ? (
          <div className="empty">{t('asset.register.empty')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('asset.register.label')}</th>
                <th>{t('asset.register.kind')}</th>
                <th>{t('asset.register.location')}</th>
                <th>{t('asset.register.serial')}</th>
                <th>{t('asset.register.status')}</th>
                <th>{t('asset.register.openOrders')}</th>
              </tr>
            </thead>
            <tbody>
              {visible.map((a) => (
                <tr key={a.id} className={a.open_orders > 0 ? 'has-orders' : undefined}>
                  <td>
                    <strong>{a.label}</strong>
                    {a.rentable && (
                      <span className="chip rentable">{t('asset.register.rentable')}</span>
                    )}
                  </td>
                  <td>{a.kind}</td>
                  <td>
                    {/* A bed-asset's location is wherever its bed is, right now. */}
                    {a.bed_id && <Icon name="bed" size={13} />} {a.location || '—'}
                  </td>
                  <td className="muted">{a.serial ?? '—'}</td>
                  <td>
                    <span className={`asset-status ${a.status}`}>{t(`asset.assetStatus.${a.status}`)}</span>
                  </td>
                  <td className={a.open_orders > 0 ? 'late' : 'muted'}>{a.open_orders}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}
