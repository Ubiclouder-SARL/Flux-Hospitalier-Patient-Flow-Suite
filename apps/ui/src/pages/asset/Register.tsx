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

  const withOrders = assets.filter((a) => a.open_orders > 0).length;

  return (
    <>
      <div className="page-head">
        <h1>{t('asset.register.title')}</h1>
        <div className="controls">
          <button onClick={() => void load()}>{t('common.retry')}</button>
        </div>
      </div>

      {error && <p className="error-text">{error}</p>}

      <div className="filter-bar">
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
      </div>

      <div className="card">
        <h2>
          {t('asset.register.count', { count: assets.length })}
          {withOrders > 0 && (
            <span className="muted"> · {t('asset.register.withOpenOrders', { count: withOrders })}</span>
          )}
        </h2>
        {assets.length === 0 ? (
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
              {assets.map((a) => (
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
