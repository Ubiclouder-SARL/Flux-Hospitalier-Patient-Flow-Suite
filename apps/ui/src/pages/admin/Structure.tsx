/**
 * The hospital's own shape.
 *
 * Hôpital → bâtiment → pôle → unité, plus the specialty list the rest of
 * the application points at. The screen is deliberately plain: one tree,
 * one inline editor, and a delete button that refuses to be the stray click
 * that takes a ward's beds out from under the desk.
 *
 * Nothing here patches local state after a write. Every verb answers with
 * `{ok, id}` and the tree is read again, because the rolled-up counts under
 * a building are not something a browser can recompute honestly after a
 * unit moves between poles — and a stale count is exactly what makes a
 * delete button lie about being safe.
 */
import { Fragment, useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Bootstrap, NodeInput, StructureNode, StructureTree } from '../../types';

/** The three levels that hang below the hospital. */
type NodeKind = 'building' | 'pole' | 'unit';

/** Everything the inline editor can be pointed at. */
type EditKind = NodeKind | 'specialty';

/** The locales a specialty is expected to carry a name in. */
const LOCALES = ['fr', 'en', 'de'] as const;

/**
 * One call site per verb per level. Pulled out so the handlers read as
 * "save this level" instead of a switch; these are arrow properties on
 * `api.admin`, so detaching them loses no binding.
 */
const NODE_API: Record<
  EditKind,
  {
    create: (body: NodeInput) => Promise<{ ok: boolean; id: string }>;
    update: (id: string, body: NodeInput) => Promise<{ ok: boolean; id: string }>;
    remove: (id: string) => Promise<{ ok: boolean }>;
  }
> = {
  building: {
    create: api.admin.createBuilding,
    update: api.admin.updateBuilding,
    remove: api.admin.deleteBuilding,
  },
  pole: {
    create: api.admin.createPole,
    update: api.admin.updatePole,
    remove: api.admin.deletePole,
  },
  unit: {
    create: api.admin.createUnit,
    update: api.admin.updateUnit,
    remove: api.admin.deleteUnit,
  },
  specialty: {
    create: api.admin.createSpecialty,
    update: api.admin.updateSpecialty,
    remove: api.admin.deleteSpecialty,
  },
};

/** What the inline editor is holding: an existing node, or a new one under `parentId`. */
interface Editing {
  kind: EditKind;
  /** `null` while creating. */
  nodeId: string | null;
  parentId: string;
}

/**
 * The editor's working copy. Numbers stay strings so a half-typed field
 * cannot silently become a zero, and a cleared field stays cleared rather
 * than snapping back to whatever was there.
 */
interface Draft {
  code: string;
  name: string;
  color: string;
  sort: string;
  active: boolean;
  primary: string;
  overflow: string[];
  bands: string[];
  labels: Record<string, string>;
}

function draftFrom(node: StructureNode | null): Draft {
  return {
    code: node?.code ?? '',
    name: node?.name ?? '',
    color: node?.color ?? '#38bdf8',
    sort: node == null ? '' : String(node.sort_order),
    active: node?.is_active ?? true,
    primary: node?.primary_specialty_id ?? '',
    overflow: [...(node?.allowed_overflow_specialty_ids ?? [])],
    bands: [...(node?.allowed_band_codes ?? [])],
    // A specialty that predates the label table still has a name; show it as
    // the French one rather than handing the editor an empty box and letting
    // the save wipe the label it was displaying.
    labels: { fr: node?.name ?? '', en: '', de: '', ...(node?.labels ?? {}) },
  };
}

/**
 * The write shape for this level. Fields the level does not own are left out
 * entirely rather than sent as nulls, so renaming a building cannot quietly
 * clear the band restriction somebody set on a unit three floors up.
 *
 * The parent is deliberately not here: the editor never decides where a new
 * node hangs, the open form does. `save` binds it.
 */
function toInput(draft: Draft, kind: EditKind, creating: boolean): NodeInput {
  const body: NodeInput = {
    name: kind === 'specialty' ? draft.labels.fr.trim() : draft.name.trim(),
  };
  if (creating && draft.code.trim()) body.code = draft.code.trim();
  if (draft.sort !== '') body.sort_order = Number(draft.sort);

  if (kind === 'specialty') {
    body.color = draft.color;
    body.is_active = draft.active;
    body.labels = draft.labels;
  } else if (kind === 'unit') {
    body.is_active = draft.active;
    body.primary_specialty_id = draft.primary || null;
    // Whatever was ticked as an overflow stops being an overflow the moment
    // it is picked as the primary; sending both would be a contradiction.
    body.allowed_overflow_specialty_ids = draft.overflow.filter((id) => id !== draft.primary);
    body.allowed_band_codes = draft.bands.length > 0 ? draft.bands : null;
  } else if (kind === 'pole') {
    body.color = draft.color;
  }
  return body;
}

/** Nodes exactly `depth` levels below `node`: buildings are 1, units are 3. */
function countAtDepth(node: StructureNode, depth: number): number {
  if (depth === 0) return 1;
  return node.children_nodes.reduce((n, c) => n + countAtDepth(c, depth - 1), 0);
}

/** Every id in the tree, for the expand/collapse-all buttons. */
function allNodeIds(node: StructureNode, acc: string[] = []): string[] {
  acc.push(node.id);
  for (const c of node.children_nodes) allNodeIds(c, acc);
  return acc;
}

function localized(labels: Record<string, string> | undefined, lang: string, fallback: string): string {
  return labels?.[lang] ?? labels?.fr ?? fallback;
}

/**
 * The editor's identity: one open form per node, plus one per "create here".
 * A string rather than a comparison so a row and the card below it can agree
 * on which form is open without sharing the `Editing` object's shape.
 */
function editingKeyOf(kind: EditKind, nodeId: string | null, parentId: string): string {
  return nodeId ?? `new:${kind}:${parentId}`;
}

/** The name placeholder each level's create form shows. */
const NAME_PLACEHOLDER: Record<EditKind, string> = {
  building: 'admin.structure.newBuildingName',
  pole: 'admin.structure.newPoleName',
  unit: 'admin.structure.newUnitName',
  specialty: 'admin.structure.newSpecialtyName',
};

/** Everything a row needs from the tab. Bundled so the recursion stays readable. */
interface RowCtx {
  boot: Bootstrap;
  busy: boolean;
  isOpen: (id: string) => boolean;
  toggle: (id: string) => void;
  editingKey: string | null;
  startEdit: (kind: EditKind, node: StructureNode) => void;
  startAdd: (kind: EditKind, parentId: string) => void;
  cancel: () => void;
  save: (kind: EditKind, nodeId: string | null, parentId: string, body: NodeInput) => Promise<void>;
  remove: (kind: EditKind, node: StructureNode) => Promise<void>;
}

export function StructureTab({ boot }: { boot: Bootstrap }) {
  const { t } = useTranslation();
  const [tree, setTree] = useState<StructureTree | null>(null);
  // `null` is the untouched default: every branch open. Enumerating ids
  // before the tree has arrived is the alternative, and it is worse — a
  // create would land in a branch nobody can see.
  const [expanded, setExpanded] = useState<Set<string> | null>(null);
  const [editing, setEditing] = useState<Editing | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const reload = useCallback(async () => {
    setBusy(true);
    try {
      setTree(await api.admin.structure());
      setError(null);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  // No `useLive` here on purpose. The live topics in `boot.modules` belong to
  // the operational modules — lits, hygiene, services — and the server does
  // not publish a `structure.` family for admin writes. Subscribing to an
  // invented prefix would mean a listener that either never fires or fires
  // for somebody else's events, and both are worse than a screen that is
  // re-read after every write, which is what this already is.

  const isOpen = useCallback((id: string) => expanded === null || expanded.has(id), [expanded]);

  const toggle = useCallback(
    (id: string) => {
      // Materialise the "everything open" default from the tree we have,
      // then flip this one branch.
      const next = new Set(expanded ?? (tree ? allNodeIds(tree.hospital) : []));
      if (next.has(id)) next.delete(id);
      else next.add(id);
      setExpanded(next);
    },
    [expanded, tree],
  );

  const openEveryBranch = useCallback(
    (open: boolean) => setExpanded(open && tree ? new Set(allNodeIds(tree.hospital)) : new Set()),
    [tree],
  );

  const startEdit = useCallback((kind: EditKind, node: StructureNode) => {
    setNote(null);
    setEditing({ kind, nodeId: node.id, parentId: node.parent_id ?? '' });
  }, []);

  const startAdd = useCallback((kind: EditKind, parentId: string) => {
    setNote(null);
    setEditing({ kind, nodeId: null, parentId });
  }, []);

  const cancel = useCallback(() => setEditing(null), []);

  const save = useCallback(
    async (kind: EditKind, nodeId: string | null, parentId: string, body: NodeInput) => {
      if (busy) return;
      setBusy(true);
      setError(null);
      try {
        if (nodeId) {
          await NODE_API[kind].update(nodeId, body);
        } else {
          // The parent travels with the save rather than with the draft: the
          // open form knows what it is a child of, and the editor has no
          // business guessing where a new unit hangs.
          const created = await NODE_API[kind].create({
            ...body,
            parent_id: parentId || null,
          });
          // Under the untouched default there is nothing to add — the new
          // node is already open. Only a set the viewer has been editing
          // needs the new id put into it, because a create that lands in a
          // collapsed branch reads as a failure.
          setExpanded((prev) => (prev === null ? prev : new Set([...prev, created.id])));
        }
        setEditing(null);
        setNote(t('admin.structure.saved'));
        await reload();
      } catch (e) {
        setError(e instanceof ApiError ? e.message : String(e));
      } finally {
        setBusy(false);
      }
    },
    [busy, reload, t],
  );

  const remove = useCallback(
    async (kind: EditKind, node: StructureNode) => {
      if (busy || !node.deletable) return;
      if (!window.confirm(t('admin.structure.confirmDelete', { name: node.name }))) return;
      setBusy(true);
      setError(null);
      try {
        await NODE_API[kind].remove(node.id);
        if (editing && editing.nodeId === node.id) setEditing(null);
        setNote(t('admin.structure.saved'));
        await reload();
      } catch (e) {
        // The 409 is the same rule the disabled button already applied,
        // arriving late because someone hung a bed off this node while the
        // screen was open. Say so; do not retry and do not pretend.
        setError(e instanceof ApiError ? e.message : String(e));
      } finally {
        setBusy(false);
      }
    },
    [busy, editing, reload, t],
  );

  const saveHospital = useCallback(
    async (name: string, timezone: string) => {
      const hospital = tree?.hospital;
      if (!hospital || busy) return;
      setBusy(true);
      setError(null);
      try {
        await api.admin.updateHospital(hospital.id, { name, timezone });
        setNote(t('admin.structure.saved'));
        await reload();
      } catch (e) {
        // A timezone the zone database does not know comes back as a 400 with
        // the bad string in it. That is the user's own typo, so it goes on
        // screen rather than being smoothed over with a fallback zone.
        setError(e instanceof ApiError ? e.message : String(e));
      } finally {
        setBusy(false);
      }
    },
    [busy, reload, t, tree],
  );

  const stats = useMemo(() => {
    const h = tree?.hospital;
    if (!h) return [];
    return [
      { value: countAtDepth(h, 1), label: t('admin.structure.buildings') },
      { value: countAtDepth(h, 2), label: t('admin.structure.poles') },
      { value: countAtDepth(h, 3), label: t('admin.structure.units') },
    ];
  }, [tree, t]);

  const hospital = tree?.hospital ?? null;
  const editingKey = editing ? editingKeyOf(editing.kind, editing.nodeId, editing.parentId) : null;
  const ctx: RowCtx = {
    boot,
    busy,
    isOpen,
    toggle,
    editingKey,
    startEdit,
    startAdd,
    cancel,
    save,
    remove,
  };

  return (
    <>
      <p className="muted">{t('admin.structure.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      {tree && <SummaryStrip stats={stats} />}

      {hospital ? (
        <HospitalCard
          hospital={hospital}
          timezone={boot.hospital?.timezone ?? ''}
          busy={busy}
          onSave={saveHospital}
        />
      ) : (
        <div className="card">
          <p className="muted">{t('common.loading')}</p>
        </div>
      )}

      <div className="card">
        <div className="row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
          <h2>{t('admin.structure.buildings')}</h2>
          <div className="row" style={{ flexWrap: 'wrap' }}>
            <button
              type="button"
              className="ghost small"
              disabled={busy || !hospital}
              onClick={() => openEveryBranch(true)}
            >
              {t('admin.structure.expand')}
            </button>
            <button
              type="button"
              className="ghost small"
              disabled={busy || !hospital}
              onClick={() => openEveryBranch(false)}
            >
              {t('admin.structure.collapse')}
            </button>
            <button
              type="button"
              className="primary"
              disabled={busy || !hospital}
              onClick={() => {
                if (hospital) startAdd('building', hospital.id);
              }}
            >
              {t('admin.structure.addBuilding')}
            </button>
          </div>
        </div>

        {hospital && hospital.children_nodes.length > 0
          ? hospital.children_nodes.map((b) => (
              <TreeRow key={b.id} ctx={ctx} node={b} kind="building" depth={0} />
            ))
          : null}

        {hospital && hospital.children_nodes.length === 0 && (
          <p className="muted">{t('admin.structure.emptyPoles')}</p>
        )}

        {hospital && editingKey === editingKeyOf('building', null, hospital.id) && (
          <div className="struct-editor">
            <NodeEditor
              kind="building"
              node={null}
              boot={boot}
              busy={busy}
              onCancel={cancel}
              onSave={(body) => save('building', null, hospital.id, body)}
            />
          </div>
        )}
      </div>

      <SpecialtiesCard ctx={ctx} specialties={tree?.specialties ?? []} />
    </>
  );
}

/**
 * The top of the tree.
 *
 * Only the name and the zone are editable, and the zone is the one field here
 * that changes what every other screen means — which is why it is a plain
 * text input the server judges, not a list we guess at from the browser's
 * own clock.
 */
function HospitalCard({
  hospital,
  timezone,
  busy,
  onSave,
}: {
  hospital: StructureNode;
  timezone: string;
  busy: boolean;
  onSave: (name: string, timezone: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState(hospital.name);
  const [zone, setZone] = useState(timezone);

  // Re-read after a reload so a rejected save leaves the field showing what
  // the hospital is actually called, not what was typed at it.
  useEffect(() => setName(hospital.name), [hospital.name]);

  return (
    <div className="card">
      <h2>{t('admin.structure.hospital')}</h2>
      <div className="menu-form-row">
        <div className="filter-group">
          <label htmlFor="struct-hosp-name">{t('admin.structure.name')}</label>
          <input
            id="struct-hosp-name"
            type="text"
            value={name}
            disabled={busy}
            onChange={(e) => setName(e.target.value)}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="struct-hosp-tz">{t('admin.structure.timezone')}</label>
          <input
            id="struct-hosp-tz"
            type="text"
            value={zone}
            disabled={busy}
            onChange={(e) => setZone(e.target.value)}
          />
          <span className="muted">{t('admin.structure.timezoneHint')}</span>
        </div>
      </div>
      <div className="row" style={{ marginTop: '0.7rem', flexWrap: 'wrap' }}>
        <span className="chip">{t('admin.structure.nBeds', { count: hospital.counts.beds })}</span>
        <span className="chip">
          {t('admin.structure.nStays', { count: hospital.counts.stays })}
        </span>
        <button
          type="button"
          className="primary"
          disabled={busy || !name.trim()}
          onClick={() => void onSave(name.trim(), zone.trim())}
        >
          {t('admin.structure.save')}
        </button>
      </div>
    </div>
  );
}

/**
 * One row of the tree, and its children.
 *
 * The counts are shown whether or not they are interesting. A pole with
 * zero beds is information — it is the row that has not been wired up yet,
 * and hiding it is how it stays that way until someone asks.
 */
function TreeRow({
  ctx,
  node,
  kind,
  depth,
}: {
  ctx: RowCtx;
  node: StructureNode;
  kind: NodeKind;
  depth: number;
}) {
  const { t } = useTranslation();
  const open = ctx.isOpen(node.id);
  const rowKey = editingKeyOf(kind, node.id, '');
  const hasChildren = node.children_nodes.length > 0;
  const childKind: NodeKind | null =
    kind === 'building' ? 'pole' : kind === 'pole' ? 'unit' : null;
  const indent = { paddingLeft: `calc(0.5rem + ${depth} * 1.2rem)` };

  // The count keys become the sentence the viewer reads, in their own
  // language, rather than a string the server wrote in ours.
  const blockers: string[] = [];
  if (node.counts.children > 0) {
    blockers.push(t('admin.structure.nChildren', { count: node.counts.children }));
  }
  if (node.counts.beds > 0) blockers.push(t('admin.structure.nBeds', { count: node.counts.beds }));
  if (node.counts.stays > 0) blockers.push(t('admin.structure.nStays', { count: node.counts.stays }));

  return (
    <>
      <div
        className={`struct-row${rowKey === ctx.editingKey ? ' editing' : ''}${
          node.is_active ? '' : ' retired'
        }`}
        style={indent}
      >
        {hasChildren ? (
          <button
            type="button"
            className="struct-caret"
            aria-expanded={open}
            aria-label={open ? t('admin.structure.collapse') : t('admin.structure.expand')}
            onClick={() => ctx.toggle(node.id)}
          >
            {open ? '▾' : '▸'}
          </button>
        ) : (
          <span className="struct-caret" aria-hidden="true" />
        )}

        <span className="chip">{node.code}</span>
        <span className="struct-name">{node.name}</span>
        {/* A unit's children are its rooms; the payload has no separate room
            count, so the child count carries it. */}
        <span className="chip">{t('admin.structure.nChildren', { count: node.counts.children })}</span>
        <span className="chip">{t('admin.structure.nBeds', { count: node.counts.beds })}</span>
        <span className="chip">{t('admin.structure.nStays', { count: node.counts.stays })}</span>
        {!node.is_active && <span className="chip warn">{t('admin.structure.retired')}</span>}

        <span className="struct-actions">
          <button
            type="button"
            className="ghost"
            disabled={ctx.busy}
            onClick={() => ctx.startEdit(kind, node)}
          >
            {t('admin.structure.rename')}
          </button>
          {childKind && (
            <button
              type="button"
              className="ghost"
              disabled={ctx.busy}
              onClick={() => ctx.startAdd(childKind, node.id)}
            >
              {childKind === 'pole'
                ? t('admin.structure.addPole')
                : t('admin.structure.addUnit')}
            </button>
          )}
          {/* The delete button is disabled rather than the 409 caught, because
              a ward's beds are not something a stray click should be able to
              take. The refusal is visible before the click, in the viewer's
              own words, and the server says so again on the way through for
              whoever was not looking. */}
          {node.deletable ? (
            <button
              type="button"
              className="ghost danger"
              disabled={ctx.busy}
              onClick={() => void ctx.remove(kind, node)}
            >
              {t('admin.structure.remove')}
            </button>
          ) : (
            <>
              <button
                type="button"
                className="ghost danger"
                disabled
                title={blockers.join(' · ')}
              >
                {t('admin.structure.remove')}
              </button>
              <span className="chip warn">
                {t('admin.structure.inUse')} {blockers.join(' · ')}
              </span>
            </>
          )}
        </span>
      </div>

      {rowKey === ctx.editingKey && (
        <div className="struct-editor" style={{ marginLeft: `${depth * 1.2}rem` }}>
          <NodeEditor
            kind={kind}
            node={node}
            boot={ctx.boot}
            busy={ctx.busy}
            onCancel={ctx.cancel}
            onSave={(body) => ctx.save(kind, node.id, node.parent_id ?? '', body)}
          />
        </div>
      )}

      {open &&
        childKind &&
        node.children_nodes.map((c) => (
          <TreeRow key={c.id} ctx={ctx} node={c} kind={childKind} depth={depth + 1} />
        ))}

      {open && childKind && !hasChildren && (
        <p className="muted" style={{ paddingLeft: `calc(1.7rem + ${depth} * 1.2rem)` }}>
          {childKind === 'unit'
            ? t('admin.structure.emptyUnits')
            : t('admin.structure.emptyPoles')}
        </p>
      )}

      {/* The create form lands where the new child will land, so the level it
          is being added to is obvious while you are typing its name. */}
      {childKind && ctx.editingKey === editingKeyOf(childKind, null, node.id) && (
        <div className="struct-editor" style={{ marginLeft: `${(depth + 1) * 1.2}rem` }}>
          <NodeEditor
            kind={childKind}
            node={null}
            boot={ctx.boot}
            busy={ctx.busy}
            onCancel={ctx.cancel}
            onSave={(body) => ctx.save(childKind, null, node.id, body)}
          />
        </div>
      )}
    </>
  );
}

/**
 * The inline form, for creating and for editing.
 *
 * It renders under the row rather than in a modal: the thing being edited
 * stays on screen while you edit it, which is the only way to know you are
 * changing the pole you meant.
 */
function NodeEditor({
  kind,
  node,
  boot,
  busy,
  onSave,
  onCancel,
}: {
  kind: EditKind;
  node: StructureNode | null;
  boot: Bootstrap;
  busy: boolean;
  onSave: (body: NodeInput) => Promise<void>;
  onCancel: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [draft, setDraft] = useState<Draft>(() => draftFrom(node));
  const isUnit = kind === 'unit';
  const isSpecialty = kind === 'specialty';
  const missingName = isSpecialty ? !draft.labels.fr.trim() : !draft.name.trim();

  return (
    <>
      <div className="menu-form-row">
        {node ? (
          <div className="filter-group">
            <label>{t('admin.structure.code')}</label>
            <div className="row">
              <span className="chip">{node.code}</span>
            </div>
            {/* The code is locked after creation because it is already baked
                into the printed room labels and into what the desk has
                memorised. Renaming is a label change; re-coding is two truths
                at once, and the ward keeps the old one. */}
            <span className="muted">{t('admin.structure.codeLocked')}</span>
          </div>
        ) : (
          <div className="filter-group">
            <label htmlFor={`struct-ed-code-${kind}`}>{t('admin.structure.code')}</label>
            <input
              id={`struct-ed-code-${kind}`}
              type="text"
              value={draft.code}
              placeholder={t('admin.structure.newCode')}
              disabled={busy}
              onChange={(e) => setDraft({ ...draft, code: e.target.value })}
            />
          </div>
        )}

        {!isSpecialty && (
          <div className="filter-group">
            <label htmlFor={`struct-ed-name-${kind}`}>{t('admin.structure.name')}</label>
            <input
              id={`struct-ed-name-${kind}`}
              type="text"
              value={draft.name}
              placeholder={t(NAME_PLACEHOLDER[kind])}
              disabled={busy}
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            />
          </div>
        )}

        {(kind === 'pole' || isSpecialty) && (
          <div className="filter-group">
            <label htmlFor={`struct-ed-color-${kind}`}>{t('admin.structure.color')}</label>
            <input
              id={`struct-ed-color-${kind}`}
              type="color"
              value={draft.color}
              disabled={busy}
              onChange={(e) => setDraft({ ...draft, color: e.target.value })}
            />
          </div>
        )}

        <div className="filter-group">
          <label htmlFor={`struct-ed-sort-${kind}`}>{t('admin.structure.sort')}</label>
          <input
            id={`struct-ed-sort-${kind}`}
            type="number"
            value={draft.sort}
            disabled={busy}
            onChange={(e) => setDraft({ ...draft, sort: e.target.value })}
          />
        </div>

        {(isUnit || isSpecialty) && (
          <div className="filter-group">
            <label htmlFor={`struct-ed-active-${kind}`}>{t('admin.structure.active')}</label>
            <span className="filter-check">
              <input
                id={`struct-ed-active-${kind}`}
                type="checkbox"
                checked={draft.active}
                disabled={busy}
                onChange={(e) => setDraft({ ...draft, active: e.target.checked })}
              />
            </span>
          </div>
        )}
      </div>

      {isUnit && (
        <>
          <div className="menu-options">
            <div className="filter-group">
              <label htmlFor={`struct-ed-primary-${kind}`}>
                {t('admin.structure.primarySpecialty')}
              </label>
              <select
                id={`struct-ed-primary-${kind}`}
                value={draft.primary}
                disabled={busy}
                onChange={(e) => {
                  const primary = e.target.value;
                  setDraft({
                    ...draft,
                    primary,
                    overflow: draft.overflow.filter((id) => id !== primary),
                  });
                }}
              >
                <option value="">{t('admin.structure.none')}</option>
                {boot.specialties.map((s) => (
                  <option key={s.id} value={s.id}>
                    {localized(s.labels, i18n.language, s.code)}
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div className="menu-options">
            <div className="filter-group">
              <label>{t('admin.structure.overflowSpecialties')}</label>
            </div>
            <div className="struct-checks">
              {boot.specialties
                .filter((s) => s.id !== draft.primary)
                .map((s) => (
                  <label key={s.id} className="inline-check">
                    <input
                      type="checkbox"
                      checked={draft.overflow.includes(s.id)}
                      disabled={busy}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          overflow: e.target.checked
                            ? [...draft.overflow, s.id]
                            : draft.overflow.filter((id) => id !== s.id),
                        })
                      }
                    />{' '}
                    {localized(s.labels, i18n.language, s.code)}{' '}
                    <span className="chip">{s.code}</span>
                  </label>
                ))}
            </div>
          </div>

          <div className="menu-options">
            <div className="filter-group">
              <label>{t('admin.structure.bandCodes')}</label>
              <span className="muted">{t('admin.structure.bandCodesHint')}</span>
            </div>
            <div className="struct-checks">
              {boot.bands.map((b) => (
                <label key={b.id} className="inline-check">
                  <input
                    type="checkbox"
                    checked={draft.bands.includes(b.code)}
                    disabled={busy}
                    onChange={(e) =>
                      setDraft({
                        ...draft,
                        bands: e.target.checked
                          ? [...draft.bands, b.code]
                          : draft.bands.filter((c) => c !== b.code),
                      })
                    }
                  />{' '}
                  {localized(b.labels, i18n.language, b.code)}{' '}
                  <span className="chip">{b.code}</span>
                </label>
              ))}
            </div>
          </div>
        </>
      )}

      {isSpecialty && (
        <div className="menu-options">
          <div className="filter-group">
            <label>{t('admin.structure.labelsFor')}</label>
          </div>
          <div className="menu-form-row">
            {LOCALES.map((loc) => (
              <div key={loc} className="filter-group">
                <label htmlFor={`struct-ed-label-${kind}-${loc}`}>{loc}</label>
                <input
                  id={`struct-ed-label-${kind}-${loc}`}
                  type="text"
                  value={draft.labels[loc] ?? ''}
                  disabled={busy}
                  onChange={(e) =>
                    setDraft({ ...draft, labels: { ...draft.labels, [loc]: e.target.value } })
                  }
                />
              </div>
            ))}
          </div>
        </div>
      )}

      <div className="row" style={{ marginTop: '0.8rem' }}>
        <button
          type="button"
          className="primary"
          disabled={busy || missingName}
          onClick={() => void onSave(toInput(draft, kind, node === null))}
        >
          {t('admin.structure.save')}
        </button>
        <button type="button" className="ghost" disabled={busy} onClick={onCancel}>
          {t('admin.structure.cancel')}
        </button>
      </div>
    </>
  );
}

/**
 * The specialty list.
 *
 * Kept beside the tree rather than in its own tab because the two questions
 * asked here are always asked together: who is this specialty, and is
 * anything still pointing at it.
 */
function SpecialtiesCard({ ctx, specialties }: { ctx: RowCtx; specialties: StructureNode[] }) {
  const { t, i18n } = useTranslation();
  const addKey = editingKeyOf('specialty', null, '');
  const adding = ctx.editingKey === addKey;

  return (
    <div className="card">
      <div className="row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
        <h2>{t('admin.structure.specialties')}</h2>
        <button
          type="button"
          className="primary"
          disabled={ctx.busy}
          onClick={() => (adding ? ctx.cancel() : ctx.startAdd('specialty', ''))}
        >
          {adding ? t('admin.structure.cancel') : t('admin.structure.addSpecialty')}
        </button>
      </div>

      <table>
        <thead>
          <tr>
            <th />
            <th>{t('admin.structure.code')}</th>
            <th>{t('admin.structure.name')}</th>
            {/* The two count columns are left without a header on purpose: the
                cells spell out what they count in the viewer's own language,
                and there is no separate noun for the second one to put here. */}
            <th />
            <th />
            <th>{t('admin.structure.active')}</th>
            <th />
          </tr>
        </thead>
        <tbody>
          {specialties.map((s) => {
            const blockers: string[] = [];
            if (s.counts.unit_links > 0) {
              blockers.push(t('admin.structure.nUnits', { count: s.counts.unit_links }));
            }
            if (s.counts.children > 0) {
              blockers.push(t('admin.structure.nPatients', { count: s.counts.children }));
            }
            const rowKey = editingKeyOf('specialty', s.id, '');
            return (
              <Fragment key={s.id}>
                <tr>
                  <td>
                    <span className="band-dot" style={{ background: s.color ?? '#94a3b8' }} />
                  </td>
                  <td>
                    <span className="chip">{s.code}</span>
                  </td>
                  <td>{localized(s.labels, i18n.language, s.name)}</td>
                  <td>{t('admin.structure.nUnits', { count: s.counts.unit_links })}</td>
                  <td>{t('admin.structure.nPatients', { count: s.counts.children })}</td>
                  <td>
                    <span className="filter-check">
                      <input
                        type="checkbox"
                        aria-label={`${localized(s.labels, i18n.language, s.code)} — ${t(
                          'admin.structure.active',
                        )}`}
                        checked={s.is_active}
                        disabled={ctx.busy}
                        onChange={(e) =>
                          void ctx.save('specialty', s.id, '', {
                            name: s.name,
                            color: s.color ?? null,
                            is_active: e.target.checked,
                            labels: s.labels ?? null,
                          })
                        }
                      />
                    </span>
                  </td>
                  <td>
                    <div className="row" style={{ flexWrap: 'wrap' }}>
                      <button
                        type="button"
                        className="ghost"
                        disabled={ctx.busy}
                        onClick={() => ctx.startEdit('specialty', s)}
                      >
                        {t('admin.structure.rename')}
                      </button>
                      {s.deletable ? (
                        <button
                          type="button"
                          className="ghost danger"
                          disabled={ctx.busy}
                          onClick={() => void ctx.remove('specialty', s)}
                        >
                          {t('admin.structure.remove')}
                        </button>
                      ) : (
                        <>
                          <button
                            type="button"
                            className="ghost danger"
                            disabled
                            title={blockers.join(' · ')}
                          >
                            {t('admin.structure.remove')}
                          </button>
                          <span className="chip warn">
                            {t('admin.structure.inUse')} {blockers.join(' · ')}
                          </span>
                        </>
                      )}
                    </div>
                  </td>
                </tr>
                {rowKey === ctx.editingKey && (
                  <tr>
                    <td colSpan={7}>
                      <div className="struct-editor">
                        <NodeEditor
                          kind="specialty"
                          node={s}
                          boot={ctx.boot}
                          busy={ctx.busy}
                          onCancel={ctx.cancel}
                          onSave={(body) => ctx.save('specialty', s.id, '', body)}
                        />
                      </div>
                    </td>
                  </tr>
                )}
              </Fragment>
            );
          })}
        </tbody>
      </table>

      {adding && (
        <div className="struct-editor" style={{ marginTop: '0.6rem' }}>
          <NodeEditor
            kind="specialty"
            node={null}
            boot={ctx.boot}
            busy={ctx.busy}
            onCancel={ctx.cancel}
            onSave={(body) => ctx.save('specialty', null, '', body)}
          />
        </div>
      )}
    </div>
  );
}
