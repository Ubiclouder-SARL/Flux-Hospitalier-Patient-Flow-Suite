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
import { api, ApiError } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Asset, AssetStatus, Bootstrap } from '../../types';

/**
 * The five the database allows, in the order a technician reads them:
 * working, broken, being fixed, on loan, finished.
 */
const STATUSES: AssetStatus[] = [
  'in_service',
  'out_of_service',
  'in_repair',
  'loaned',
  'retired',
];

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
  const [editing, setEditing] = useState<Asset | null>(null);
  const [savedNote, setSavedNote] = useState<string | null>(null);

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
    const c = { in_service: 0, unavailable: 0, withOrders: 0 };
    for (const a of visible) {
      if (a.status === 'in_service') c.in_service += 1;
      // Out of service, in repair and on loan all mean the same thing to
      // someone looking for a working fridge: not available right now.
      else if (a.status !== 'retired') c.unavailable += 1;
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
      {savedNote && <p className="save-note">{savedNote}</p>}

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="assets" units={exportUnits(scope, boot)} />}
      >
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
            {STATUSES.map((s) => (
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
          {
            value: counts.unavailable,
            label: t('asset.register.unavailable'),
            tone: counts.unavailable > 0 ? 'warn' : 'default',
          },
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
                <th aria-label={t('common.actions')} />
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
                    <span className={`asset-status ${a.status}`}>
                      {t(`asset.assetStatus.${a.status}`)}
                    </span>
                  </td>
                  <td className={a.open_orders > 0 ? 'late' : 'muted'}>{a.open_orders}</td>
                  <td className="row-actions">
                    <button className="ghost" onClick={() => setEditing(a)}>
                      {t('common.edit')}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>

      {editing && (
        <AssetEditor
          boot={boot}
          asset={editing}
          onClose={() => setEditing(null)}
          onSaved={(saved) => {
            setEditing(null);
            setSavedNote(t('asset.editor.saved', { label: saved.label }));
            void load();
          }}
        />
      )}
    </>
  );
}

/**
 * Editing one asset.
 *
 * Every nullable field here is genuinely clearable, because the server now
 * distinguishes `null` from absent. An emptied box is sent as `null`, which
 * is the verb for "take that away" — the alternative, sending `""`, would
 * store an empty string in a column that should read nothing.
 *
 * The bed slot can be freed but not filled from here. Filling it means
 * knowing which beds exist and which are free, which is the bed register's
 * job and needs a list this module's caller is not necessarily allowed to
 * see. Clearing is the operation that matters at a desk: the kit came out of
 * the room and the register has to stop saying it is in there.
 */
function AssetEditor({
  boot,
  asset,
  onClose,
  onSaved,
}: {
  boot: Bootstrap;
  asset: Asset;
  onClose: () => void;
  onSaved: (saved: Asset) => void;
}) {
  const { t } = useTranslation();
  const [label, setLabel] = useState(asset.label);
  const [serial, setSerial] = useState(asset.serial ?? '');
  const [vendor, setVendor] = useState(asset.vendor ?? '');
  const [model, setModel] = useState(asset.model ?? '');
  const [status, setStatus] = useState<AssetStatus>((asset.status as AssetStatus) ?? 'in_service');
  const [unitId, setUnitId] = useState(asset.unit_id ?? '');
  const [rentable, setRentable] = useState(asset.rentable);
  const [notes, setNotes] = useState(asset.notes ?? '');
  const [freeTheBed, setFreeTheBed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const installed = !!asset.bed_id && !freeTheBed;

  const units = useMemo(
    () => [...boot.units].sort((a, b) => a.name.localeCompare(b.name)),
    [boot.units],
  );

  const canSave = label.trim() !== '';

  // Retiring is not a label change. The server cancels every open, in-progress
  // and blocked order on the asset when it goes retired, because an order to
  // fix something that has left the building cannot be completed. Saying so
  // before the click is the difference between a deliberate decision and a
  // surprise discovered afterwards.
  const retiring = status === 'retired' && asset.status !== 'retired';
  const willCancel = retiring && asset.open_orders > 0;

  async function save() {
    if (!canSave) return;
    setBusy(true);
    setError(null);
    try {
      const saved = await api.materiel.updateAsset(asset.id, {
        label: label.trim(),
        serial: serial.trim() || null,
        vendor: vendor.trim() || null,
        model: model.trim() || null,
        status,
        rentable,
        notes: notes.trim() || null,
        // A bed-installed asset keeps resolving its location through the bed;
        // writing a unit onto it as well would put two answers in one row.
        unit_id: installed ? null : unitId || null,
        bed_id: freeTheBed ? null : asset.bed_id,
      });
      onSaved(saved);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>
            {t('asset.editor.title')} — {asset.label}
          </h2>
        </div>
        <div className="modal-body stack">
          {error && <p className="error-text">{error}</p>}

          {willCancel && (
            <p className="warn-text">
              {t('asset.editor.retireWarning', { count: asset.open_orders })}
            </p>
          )}

          <div className="grid-controls">
            <div>
              <label htmlFor="ae-label">{t('asset.register.label')}</label>
              <input id="ae-label" value={label} onChange={(e) => setLabel(e.target.value)} />
            </div>
            <div>
              <label htmlFor="ae-kind">{t('asset.register.kind')}</label>
              {/* The kind is what the compatibility and plan rules key on.
                  Changing it on a live asset would silently re-file it under
                  a different set of rules, so it is read here, not typed. */}
              <input id="ae-kind" value={asset.kind} disabled />
            </div>
            <div>
              <label htmlFor="ae-status">{t('asset.register.status')}</label>
              <select
                id="ae-status"
                value={status}
                disabled={busy}
                onChange={(e) => setStatus(e.target.value as AssetStatus)}
              >
                {STATUSES.map((s) => (
                  <option key={s} value={s}>
                    {t(`asset.assetStatus.${s}`)}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label htmlFor="ae-serial">{t('asset.register.serial')}</label>
              <input
                id="ae-serial"
                value={serial}
                placeholder={t('asset.editor.clearHint')}
                onChange={(e) => setSerial(e.target.value)}
              />
            </div>
            <div>
              <label htmlFor="ae-vendor">{t('asset.editor.vendor')}</label>
              <input id="ae-vendor" value={vendor} onChange={(e) => setVendor(e.target.value)} />
            </div>
            <div>
              <label htmlFor="ae-model">{t('asset.editor.model')}</label>
              <input id="ae-model" value={model} onChange={(e) => setModel(e.target.value)} />
            </div>
            <div>
              <label htmlFor="ae-unit">{t('asset.editor.unit')}</label>
              <select
                id="ae-unit"
                value={installed ? '' : unitId}
                disabled={installed || busy}
                onChange={(e) => setUnitId(e.target.value)}
              >
                <option value="">{t('common.none')}</option>
                {units.map((u) => (
                  <option key={u.id} value={u.id}>
                    {u.name}
                  </option>
                ))}
              </select>
              {installed && (
                <p className="field-hint">{t('asset.editor.unitThroughBed')}</p>
              )}
            </div>
            <div>
              <label>{t('asset.register.rentable')}</label>
              <label className="checkbox-line">
                <input type="checkbox" checked={rentable} onChange={(e) => setRentable(e.target.checked)} />{' '}
                {t('asset.editor.rentableYes')}
              </label>
            </div>
          </div>

          <div>
            <label htmlFor="ae-notes">{t('asset.editor.notes')}</label>
            <textarea
              id="ae-notes"
              rows={3}
              value={notes}
              placeholder={t('asset.editor.clearHint')}
              onChange={(e) => setNotes(e.target.value)}
            />
          </div>

          {asset.bed_id && (
            <label className="checkbox-line">
              <input
                type="checkbox"
                checked={freeTheBed}
                disabled={busy}
                onChange={(e) => setFreeTheBed(e.target.checked)}
              />{' '}
              {t('asset.editor.freeTheBed', { location: asset.location })}
            </label>
          )}
        </div>
        <div className="modal-foot">
          <button className="ghost" onClick={onClose} disabled={busy}>
            {t('common.cancel')}
          </button>
          <button className="primary" onClick={() => void save()} disabled={busy || !canSave}>
            {t('common.save')}
          </button>
        </div>
      </div>
    </div>
  );
}
