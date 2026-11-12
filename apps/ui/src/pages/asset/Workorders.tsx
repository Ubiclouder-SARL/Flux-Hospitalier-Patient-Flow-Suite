/**
 * Work orders — the technical services worklist.
 *
 * Ordered by priority rather than arrival, because a broken rail beats a noisy
 * door lock no matter who called first. Overdue orders float to the top of their
 * priority band.
 *
 * Closing an order is the thing that gives a bed back: the Verrou the order
 * laid lifts on `done` and `cancelled` and on nothing else. The response tells
 * us which bed that freed, so the button says what actually happened instead of
 * just disappearing.
 *
 * Raising an order lives here too. Whoever spots the broken thing is the one
 * standing next to it with a phone full of evidence, so the form takes the
 * photos with the report rather than making the finder chase the system
 * afterwards — and by the time the crew reads the order, the photos are the
 * report.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { PrintButton, printStamp } from '../../print';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { Icon } from '../../components/Icon';
import { FilterBar } from '../../components/FilterBar';
import { ScopePicker, scopeUnitIds, unitInScope, exportUnits } from '../../components/ScopePicker';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Asset, Bootstrap, WorkOrder, WorkOrderPhoto, WorkOrderStatus } from '../../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** Highest first — the order the crew should read the list in. */
const PRIORITY_RANK: Record<string, number> = { urgent: 0, high: 1, medium: 2, low: 3 };

/**
 * What the upload endpoint allows per order, mirrored client-side so the user
 * is stopped at the file picker rather than after a 5 MB round trip.
 */
const MAX_PHOTOS = 4;
const MAX_PHOTO_BYTES = 5 * 1024 * 1024;

/** Sentinel in the target select meaning "not in the register". */
const FREE_TARGET = '__free__';

/**
 * The backend's CreateOrder accepts `unit_id`; the wrapper's body type in
 * api.ts predates it. Widening here keeps the call honest without touching
 * the shared file.
 */
type CreateOrderBody = Parameters<typeof api.materiel.createWorkorder>[0] & {
  unit_id?: string | null;
};

/** Transitions offered from each state. `done`/`cancelled` are terminal. */
function nextStates(s: WorkOrderStatus): WorkOrderStatus[] {
  if (s === 'open') return ['in_progress', 'blocked', 'cancelled'];
  if (s === 'in_progress') return ['blocked', 'done', 'cancelled'];
  if (s === 'blocked') return ['in_progress', 'cancelled'];
  return [];
}

export function AssetWorkordersPage({ boot }: Props) {
  const { t } = useTranslation();
  const [orders, setOrders] = useState<WorkOrder[]>([]);
  const [statusFilter, setStatusFilter] = useState('');
  const [priorityFilter, setPriorityFilter] = useState('');
  const [unitFilter, setUnitFilter] = useState('');
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [released, setReleased] = useState<string | null>(null);
  const [created, setCreated] = useState<string | null>(null);
  const [photoFail, setPhotoFail] = useState<string | null>(null);

  // --- the creation form -------------------------------------------------
  const [creating, setCreating] = useState(false);
  const [assets, setAssets] = useState<Asset[]>([]);
  const [title, setTitle] = useState('');
  const [situation, setSituation] = useState('');
  const [explanation, setExplanation] = useState('');
  const [kind, setKind] = useState('corrective');
  const [priority, setPriority] = useState('medium');
  const [targetMode, setTargetMode] = useState<'asset' | 'free'>('asset');
  const [assetId, setAssetId] = useState('');
  const [freeTarget, setFreeTarget] = useState('');
  const [unitId, setUnitId] = useState('');
  const [due, setDue] = useState('');
  const [formError, setFormError] = useState<string | null>(null);
  const [picked, setPicked] = useState<{ file: File; url: string }[]>([]);

  // --- the photo viewer on existing rows ---------------------------------
  const [photosOpen, setPhotosOpen] = useState<string | null>(null);
  const [photoList, setPhotoList] = useState<WorkOrderPhoto[]>([]);
  const [photoUrls, setPhotoUrls] = useState<string[]>([]);
  const [photoCounts, setPhotoCounts] = useState<Record<string, number>>({});
  const [photoBusy, setPhotoBusy] = useState(false);
  const [photoErr, setPhotoErr] = useState<string | null>(null);

  // Refs so the unmount cleanup and the in-flight guards see the live values
  // rather than whatever the first render closed over.
  const openRef = useRef<string | null>(null);
  const viewUrlsRef = useRef<string[]>([]);
  const pickedRef = useRef(picked);

  useEffect(() => {
    pickedRef.current = picked;
  }, [picked]);

  // Object URLs are process-wide until revoked; leaving them behind on unmount
  // pins every photo the session ever touched in memory.
  useEffect(
    () => () => {
      viewUrlsRef.current.forEach((u) => URL.revokeObjectURL(u));
      pickedRef.current.forEach((p) => URL.revokeObjectURL(p.url));
    },
    [],
  );

  const load = useCallback(async () => {
    try {
      setOrders(
        await api.materiel.workorders({
          status: statusFilter || undefined,
          priority: priorityFilter || undefined,
          units: unitFilter ? scopeUnitIds(unitFilter, boot).join(',') : undefined,
        }),
      );
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [statusFilter, priorityFilter, unitFilter, boot]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'materiel', () => void load(), ['bed.']), () => void load());

  /**
   * The strip counts the orders actually on screen, so it agrees with the
   * list under it. Overdue gets the warning because it is the one that is
   * already late rather than merely open.
   */
  const counts = useMemo(() => {
    const c = { open: 0, in_progress: 0, blocked: 0, overdue: 0 };
    for (const o of orders) {
      if (o.status === 'open') c.open += 1;
      else if (o.status === 'in_progress') c.in_progress += 1;
      else if (o.status === 'blocked') c.blocked += 1;
      if (o.overdue) c.overdue += 1;
    }
    return c;
  }, [orders]);

  const sorted = useMemo(
    () =>
      [...orders].sort(
        (a, b) =>
          Number(b.overdue) - Number(a.overdue) ||
          (PRIORITY_RANK[a.priority] ?? 9) - (PRIORITY_RANK[b.priority] ?? 9) ||
          new Date(a.created_at).getTime() - new Date(b.created_at).getTime(),
      ),
    [orders],
  );

  async function setStatus(o: WorkOrder, status: WorkOrderStatus) {
    setBusy(o.id);
    try {
      const res = await api.materiel.setWorkorderStatus(o.id, status);
      // Say which bed came back, so the close is visibly the thing that did it.
      setReleased(
        res.released_bed
          ? t('asset.workorders.releasedBed', { bed: o.bed_label ?? res.released_bed })
          : null,
      );
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  // --- creation ----------------------------------------------------------

  function openCreate() {
    setCreating(true);
    setCreated(null);
    setPhotoFail(null);
    if (assets.length === 0) {
      // The register is not in the boot payload, so it comes on demand —
      // the same 2000 the Plans page asks for, so a big hospital's
      // register is not silently truncated in the target list.
      void api.materiel
        .assets({ limit: 2000 })
        .then(setAssets)
        .catch((e) => setError(String(e)));
    }
  }

  function resetForm() {
    picked.forEach((p) => URL.revokeObjectURL(p.url));
    setPicked([]);
    setTitle('');
    setSituation('');
    setExplanation('');
    setKind('corrective');
    setPriority('medium');
    setTargetMode('asset');
    setAssetId('');
    setFreeTarget('');
    setUnitId('');
    setDue('');
    setFormError(null);
  }

  function closeCreate() {
    setCreating(false);
    resetForm();
  }

  function onTargetChange(value: string) {
    if (value === FREE_TARGET) {
      setTargetMode('free');
      setAssetId('');
      setUnitId('');
      return;
    }
    setTargetMode('asset');
    setAssetId(value);
    // A registered asset carries its own unit; the job belongs where the
    // thing actually is, so the unit follows the asset and the user cannot
    // disagree with the register.
    const a = assets.find((x) => x.id === value);
    setUnitId(a?.unit_id ?? '');
  }

  function onPickFiles(e: React.ChangeEvent<HTMLInputElement>) {
    const incoming = Array.from(e.target.files ?? []);
    // Reset so the same file can be picked again after a removal.
    e.target.value = '';
    if (incoming.length === 0) return;
    const room = MAX_PHOTOS - picked.length;
    if (incoming.length > room) setFormError(t('asset.workorders.photoLimit'));
    const accepted: { file: File; url: string }[] = [];
    for (const f of incoming) {
      if (f.size > MAX_PHOTO_BYTES) {
        setFormError(t('asset.workorders.photoTooBig'));
        continue;
      }
      if (accepted.length >= room) break;
      accepted.push({ file: f, url: URL.createObjectURL(f) });
    }
    if (accepted.length > 0) setPicked((p) => [...p, ...accepted]);
  }

  function removePhoto(index: number) {
    const gone = picked[index];
    if (!gone) return;
    URL.revokeObjectURL(gone.url);
    setPicked(picked.filter((_, i) => i !== index));
    setFormError(null);
  }

  async function submitCreate() {
    if (!title.trim()) {
      setFormError(t('common.required'));
      return;
    }
    setBusy('new');
    setFormError(null);
    // The API has exactly one free-text field. The Situation is the report
    // itself, so it owns `detail`; the Explanation is the reporter's extra
    // context and rides along behind a blank line, so the two stay readable
    // apart when someone opens the order weeks later.
    const detail = [situation.trim(), explanation.trim()].filter(Boolean).join('\n\n') || null;
    const files = picked.map((p) => p.file);
    const body: CreateOrderBody = {
      title: title.trim(),
      detail,
      kind,
      priority,
      due_at: due ? new Date(due).toISOString() : null,
      unit_id: unitId || null,
    };
    // Exactly one of asset_id / target_label reaches the server.
    if (targetMode === 'asset') body.asset_id = assetId || null;
    else body.target_label = freeTarget.trim() || null;
    try {
      const order = await api.materiel.createWorkorder(body);
      setCreated(t('asset.workorders.created'));
      setCreating(false);
      resetForm();
      // The upload endpoint needs the order to exist, so the photos ride
      // after the create. If they fail the order is still raised — say so
      // plainly instead of pretending the whole report was lost.
      if (files.length > 0) {
        try {
          await api.materiel.uploadPhotos(order.id, files);
        } catch (e) {
          setPhotoFail(String(e));
        }
      }
      await load();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(null);
    }
  }

  const targetAsset = assets.find((a) => a.id === assetId) ?? null;
  const unitLocked = targetMode === 'asset' && !!targetAsset?.unit_id;
  const targetChosen = targetMode === 'asset' ? assetId !== '' : freeTarget.trim() !== '';

  // --- photo viewer --------------------------------------------------------

  /** Hand back every object URL the row viewer currently holds. */
  function revokeViewUrls() {
    viewUrlsRef.current.forEach((u) => URL.revokeObjectURL(u));
    viewUrlsRef.current = [];
    setPhotoUrls([]);
  }

  /**
   * Expand one row's photos at a time. The metadata and the bytes are only
   * fetched when someone actually asks to see them — most orders never get
   * opened, and their photos should cost nothing until then.
   */
  async function togglePhotos(orderId: string) {
    if (openRef.current === orderId) {
      openRef.current = null;
      setPhotosOpen(null);
      revokeViewUrls();
      setPhotoList([]);
      setPhotoErr(null);
      return;
    }
    openRef.current = orderId;
    setPhotosOpen(orderId);
    revokeViewUrls();
    setPhotoErr(null);
    setPhotoBusy(true);
    try {
      const photos = await api.materiel.photos(orderId);
      setPhotoCounts((c) => ({ ...c, [orderId]: photos.length }));
      if (openRef.current !== orderId) return;
      setPhotoList(photos);
      // An <img src> cannot carry the bearer token, so each photo comes back
      // as an object URL we own and must later revoke.
      const urls = await Promise.all(photos.map((p) => api.materiel.photoBlobUrl(p.stored_name)));
      if (openRef.current !== orderId) {
        // Collapsed while the bytes were in flight — hand them straight back
        // rather than leaking URLs nothing points at anymore.
        urls.forEach((u) => URL.revokeObjectURL(u));
        return;
      }
      viewUrlsRef.current = urls;
      setPhotoUrls(urls);
    } catch (e) {
      if (openRef.current === orderId) setPhotoErr(String(e));
    } finally {
      setPhotoBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('asset.workorders.title')}</h1>
        {!creating && (
          <div className="controls">
            <PrintButton
              doc={() => ({
                title: t('print.workorders.title', 'Ordres de travail'),
                subtitle: unitFilter
                  ? boot.units.find((u) => u.id === unitFilter)?.name ?? ''
                  : t('print.allUnits', 'Toutes unités'),
                landscape: true,
                tables: [
                  {
                    columns: [
                      t('common.priority'),
                      t('common.state'),
                      t('print.workorders.asset', 'Équipement'),
                      t('common.unit'),
                      t('print.workorders.due', 'Échéance'),
                      t('print.workorders.reported', 'Signalé par'),
                      t('print.workorders.detail', 'Détail'),
                    ],
                    rows: sorted.map((o) => [
                      t(`asset.priority.${o.priority}`),
                      t(`asset.orderStatus.${o.status}`),
                      o.asset_label ?? o.target_label ?? '—',
                      o.unit_name ?? '—',
                      o.due_at ? printStamp(o.due_at) : '—',
                      o.reported_by ?? '—',
                      o.detail ?? '',
                    ]),
                  },
                ],
                signature: t('print.workorders.signature', 'Technicien'),
              })}
            />
            <button className="primary" onClick={openCreate}>
              <Icon name="plus" size={13} /> {t('asset.workorders.create')}
            </button>
          </div>
        )}
      </div>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="work_orders" units={exportUnits(unitFilter, boot)} />}
      >
        <div className="filter-group">
          <label htmlFor="wo-state">{t('common.state')}</label>
          <select id="wo-state" value={statusFilter} onChange={(e) => setStatusFilter(e.target.value)}>
            <option value="">{t('asset.workorders.openStates')}</option>
            {['open', 'in_progress', 'blocked', 'done', 'cancelled'].map((s) => (
              <option key={s} value={s}>
                {t(`asset.orderStatus.${s}`)}
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="wo-priority">{t('common.priority')}</label>
          <select
            id="wo-priority"
            value={priorityFilter}
            onChange={(e) => setPriorityFilter(e.target.value)}
          >
            <option value="">{t('asset.workorders.allPriorities')}</option>
            {['urgent', 'high', 'medium', 'low'].map((p) => (
              <option key={p} value={p}>
                {t(`asset.priority.${p}`)}
              </option>
            ))}
          </select>
        </div>
        <ScopePicker boot={boot} value={unitFilter} onChange={setUnitFilter} id="wo-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {released && <p className="save-note">{released}</p>}
      {created && <p className="ok-text">{created}</p>}
      {photoFail && (
        <p className="error-text">
          {t('asset.workorders.photos')} — {photoFail}
        </p>
      )}

      <SummaryStrip
        stats={[
          { value: counts.open, label: t('asset.orderStatus.open') },
          { value: counts.in_progress, label: t('asset.orderStatus.in_progress') },
          {
            value: counts.blocked,
            label: t('asset.orderStatus.blocked'),
            tone: counts.blocked > 0 ? 'warn' : 'default',
          },
          {
            value: counts.overdue,
            label: t('asset.workorders.overdueCount'),
            tone: counts.overdue > 0 ? 'warn' : 'default',
          },
        ]}
      />

      {creating && (
        <div className="card">
          <h2>{t('asset.workorders.newOrder')}</h2>
          {formError && <p className="error-text">{formError}</p>}

          <div className="menu-form-row">
            <div className="filter-group">
              <label htmlFor="wo-new-title">
                {t('asset.workorders.title')} <span className="muted">({t('common.required')})</span>
              </label>
              <input
                id="wo-new-title"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
              />
            </div>
            <div className="filter-group">
              <label htmlFor="wo-new-kind">{t('asset.register.kind')}</label>
              <select id="wo-new-kind" value={kind} onChange={(e) => setKind(e.target.value)}>
                {['corrective', 'preventive', 'inspection'].map((k) => (
                  <option key={k} value={k}>
                    {t(`asset.orderKind.${k}`)}
                  </option>
                ))}
              </select>
            </div>
            <div className="filter-group">
              <label htmlFor="wo-new-priority">{t('common.priority')}</label>
              <select
                id="wo-new-priority"
                value={priority}
                onChange={(e) => setPriority(e.target.value)}
              >
                {['low', 'medium', 'high', 'urgent'].map((p) => (
                  <option key={p} value={p}>
                    {t(`asset.priority.${p}`)}
                  </option>
                ))}
              </select>
            </div>
            <div className="filter-group">
              <label htmlFor="wo-new-due">
                {t('asset.workorders.due')} <span className="muted">({t('common.optional')})</span>
              </label>
              <input
                id="wo-new-due"
                type="datetime-local"
                value={due}
                onChange={(e) => setDue(e.target.value)}
              />
            </div>
          </div>

          <div className="filter-group" style={{ marginTop: '0.6rem' }}>
            <label htmlFor="wo-new-situation">{t('asset.workorders.situation')}</label>
            <textarea
              id="wo-new-situation"
              rows={3}
              value={situation}
              onChange={(e) => setSituation(e.target.value)}
            />
            <span className="muted">{t('asset.workorders.situationHint')}</span>
          </div>

          <div className="filter-group" style={{ marginTop: '0.6rem' }}>
            <label htmlFor="wo-new-explanation">
              {t('asset.workorders.explanation')}{' '}
              <span className="muted">({t('common.optional')})</span>
            </label>
            <textarea
              id="wo-new-explanation"
              rows={2}
              value={explanation}
              onChange={(e) => setExplanation(e.target.value)}
            />
          </div>

          <div className="menu-form-row" style={{ marginTop: '0.6rem' }}>
            <div className="filter-group">
              <label htmlFor="wo-new-target">{t('asset.workorders.target')}</label>
              <select
                id="wo-new-target"
                value={targetMode === 'free' ? FREE_TARGET : assetId}
                onChange={(e) => onTargetChange(e.target.value)}
              >
                <option value="">{t('common.select')}</option>
                {assets
                  .filter((a) => unitInScope(unitFilter, a.unit_id, boot))
                  .map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.label}
                      {a.serial ? ` · ${a.serial}` : ''}
                    </option>
                  ))}
                <option value={FREE_TARGET}>{t('asset.workorders.freeTarget')}</option>
              </select>
            </div>
            {targetMode === 'free' && (
              <div className="filter-group">
                <label htmlFor="wo-new-freetarget">{t('asset.workorders.freeTarget')}</label>
                <input
                  id="wo-new-freetarget"
                  value={freeTarget}
                  onChange={(e) => setFreeTarget(e.target.value)}
                />
              </div>
            )}
            <div className="filter-group">
              <label htmlFor="wo-new-unit">{t('common.unit')}</label>
              <select
                id="wo-new-unit"
                value={unitId}
                disabled={unitLocked}
                onChange={(e) => setUnitId(e.target.value)}
              >
                <option value="">{t('common.select')}</option>
                {boot.units
                  .filter((u) => unitInScope(unitFilter, u.id, boot))
                  .map((u) => (
                    <option key={u.id} value={u.id}>
                      {u.name}
                    </option>
                  ))}
              </select>
              {unitLocked && (
                <span className="muted">{targetAsset?.location ?? targetAsset?.label ?? ''}</span>
              )}
            </div>
          </div>

          <div className="filter-group" style={{ marginTop: '0.8rem' }}>
            <strong>{t('asset.workorders.photos')}</strong>
            <div style={{ marginTop: '0.3rem' }}>
              <label htmlFor="wo-new-photos">{t('asset.workorders.addPhotos')}</label>{' '}
              <input
                id="wo-new-photos"
                type="file"
                accept="image/*"
                multiple
                disabled={picked.length >= MAX_PHOTOS}
                onChange={onPickFiles}
              />
            </div>
            <span className="muted">{t('asset.workorders.photoLimit')}</span>
            {picked.length > 0 && (
              <div
                style={{
                  display: 'flex',
                  flexWrap: 'wrap',
                  gap: '0.5rem',
                  marginTop: '0.5rem',
                }}
              >
                {picked.map((p, i) => (
                  <span key={p.url} style={{ position: 'relative', display: 'inline-block' }}>
                    <img
                      src={p.url}
                      alt={p.file.name}
                      style={{
                        width: 110,
                        height: 82,
                        objectFit: 'cover',
                        borderRadius: 'var(--radius-sm)',
                        border: '1px solid var(--border)',
                        display: 'block',
                      }}
                    />
                    <button
                      type="button"
                      className="ghost"
                      aria-label={`${t('common.delete')} — ${p.file.name}`}
                      disabled={busy === 'new'}
                      onClick={() => removePhoto(i)}
                      style={{ position: 'absolute', top: 2, right: 2, padding: '0.1rem 0.3rem' }}
                    >
                      <Icon name="close" size={11} />
                    </button>
                  </span>
                ))}
              </div>
            )}
          </div>

          <div style={{ display: 'flex', gap: '0.5rem', marginTop: '0.8rem' }}>
            <button
              className="primary"
              disabled={busy === 'new' || !title.trim() || !targetChosen}
              onClick={() => void submitCreate()}
            >
              {busy === 'new' ? t('common.loading') : t('common.save')}
            </button>
            <button className="ghost" disabled={busy === 'new'} onClick={closeCreate}>
              {t('common.cancel')}
            </button>
          </div>
        </div>
      )}

      {sorted.length === 0 ? (
        <div className="card">
          <div className="empty">{t('asset.workorders.empty')}</div>
        </div>
      ) : (
        sorted.map((o) => (
          <div className={`card wo-card ${o.priority}`} key={o.id}>
            <div className="wo-head">
              <span className={`wo-priority ${o.priority}`}>{t(`asset.priority.${o.priority}`)}</span>
              <strong className="wo-title">{o.title}</strong>
              <span className={`wo-status ${o.status}`}>{t(`asset.orderStatus.${o.status}`)}</span>
              {o.overdue && (
                <span className="wo-overdue">
                  <Icon name="warn" size={13} /> {t('asset.workorders.overdue')}
                </span>
              )}
            </div>

            <div className="wo-meta">
              {o.asset_label && (
                <span className="chip">
                  <Icon name="asset" size={13} /> {o.asset_label}
                  {o.asset_kind ? ` · ${o.asset_kind}` : ''}
                </span>
              )}
              {!o.asset_label && o.target_label && (
                <span className="chip">{o.target_label}</span>
              )}
              {o.unit_name && <span className="chip">{o.unit_name}</span>}
              {o.bed_label && <span className="chip">{o.bed_label}</span>}
              <span className="chip">
                {t(`asset.orderKind.${o.kind}`)}
              </span>
              {o.assigned_name ? (
                <span className="chip">
                  <Icon name="users" size={13} /> {o.assigned_name}
                </span>
              ) : (
                <span className="chip unassigned">{t('asset.workorders.unassigned')}</span>
              )}
              {o.reported_by && (
                <span className="muted wo-reported">
                  {t('asset.workorders.reportedBy')}: {o.reported_by}
                </span>
              )}
              {o.due_at && (
                <span className={`muted wo-due${o.overdue ? ' late' : ''}`}>
                  {t('asset.workorders.due')}: {new Date(o.due_at).toLocaleString()}
                </span>
              )}
              <button
                type="button"
                className="chip"
                disabled={photoBusy}
                onClick={() => void togglePhotos(o.id)}
              >
                <Icon name="eye" size={13} /> {t('asset.workorders.photos')}
                {photoCounts[o.id] !== undefined ? ` · ${photoCounts[o.id]}` : ''}
              </button>
            </div>

            {o.detail && <p className="wo-detail">{o.detail}</p>}

            {photosOpen === o.id && (
              <div
                style={{
                  display: 'flex',
                  flexWrap: 'wrap',
                  gap: '0.5rem',
                  marginTop: '0.5rem',
                }}
              >
                {photoBusy && <span className="muted">{t('common.loading')}</span>}
                {!photoBusy && photoErr && <span className="error-text">{photoErr}</span>}
                {!photoBusy && !photoErr && photoList.length === 0 && (
                  <span className="muted">{t('common.none')}</span>
                )}
                {photoUrls.map((url, i) => (
                  <img
                    key={url}
                    src={url}
                    alt={photoList[i]?.original_name ?? ''}
                    title={photoList[i]?.original_name ?? undefined}
                    style={{
                      width: 140,
                      height: 105,
                      objectFit: 'cover',
                      borderRadius: 'var(--radius-sm)',
                      border: '1px solid var(--border)',
                    }}
                  />
                ))}
              </div>
            )}

            {nextStates(o.status).length > 0 && (
              <div className="wo-actions">
                {nextStates(o.status).map((s) => (
                  <button
                    key={s}
                    className={s === 'cancelled' ? 'ghost' : s === 'done' ? 'primary' : undefined}
                    disabled={busy === o.id}
                    onClick={() => void setStatus(o, s)}
                  >
                    {t(`asset.workorders.to.${s}`)}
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
