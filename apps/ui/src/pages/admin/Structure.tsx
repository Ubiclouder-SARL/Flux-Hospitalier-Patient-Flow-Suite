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
import type { Bed, Bootstrap, NodeInput, RoomType, StructureNode, StructureTree, UnitProfile } from '../../types';

/**
 * The levels that hang below the hospital.
 *
 * Rooms and beds have been arriving in the same payload all along, as
 * `children_nodes` of a unit and of a room respectively — the tree was
 * built for them and the screen just never went past the unit.
 */
type NodeKind = 'building' | 'pole' | 'unit' | 'room' | 'bed';

/** Everything the inline editor can be pointed at. */
type EditKind = NodeKind | 'specialty';

/**
 * The levels that go through the generic `NodeInput` write path. Rooms
 * and beds are excluded because their bodies carry a capacity and a grade
 * pair that `NodeInput` has no field for; they use `saveRoom`/`saveBed`.
 */
type NodeWriteKind = Exclude<EditKind, 'room' | 'bed'>;

/** The locales a specialty is expected to carry a name in. */
const LOCALES = ['fr', 'en', 'de'] as const;

/**
 * One call site per verb per level. Pulled out so the handlers read as
 * "save this level" instead of a switch; these are arrow properties on
 * `api.admin`, so detaching them loses no binding.
 *
 * Rooms and beds are deliberately absent: their bodies carry a capacity
 * and a grade pair that `NodeInput` has no field for, so forcing them in
 * here would drop half of what was typed. They go through `saveRoom` and
 * `saveBed` instead.
 */
const NODE_API: Record<
  NodeWriteKind,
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
  profile: string;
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
    profile: node?.profile_code ?? 'general',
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
    body.profile_code = draft.profile || 'general';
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
  room: 'admin.structure.newRoomName',
  bed: 'admin.structure.newBedName',
};

/** The "add a child of this kind" button, per child level. */
const ADD_LABEL: Record<NodeKind, string> = {
  building: 'admin.structure.addBuilding',
  pole: 'admin.structure.addPole',
  unit: 'admin.structure.addUnit',
  room: 'admin.structure.addRoom',
  bed: 'admin.structure.addBed',
};

/** What an empty branch of this kind says about itself. */
const EMPTY_LABEL: Record<NodeKind, string> = {
  building: 'admin.structure.emptyBuildings',
  pole: 'admin.structure.emptyPoles',
  unit: 'admin.structure.emptyUnits',
  room: 'admin.structure.emptyRooms',
  bed: 'admin.structure.emptyBeds',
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
  save: (
    kind: NodeWriteKind,
    nodeId: string | null,
    parentId: string,
    body: NodeInput,
  ) => Promise<void>;
  remove: (kind: EditKind, node: StructureNode) => Promise<void>;
  /** Rooms and beds take bodies the node levels have no field for — a
   *  capacity and a type on one side, a grade and a batch count on the
   *  other — so they get their own write path rather than being squeezed
   *  into `NodeInput` and quietly dropping half of what was typed. */
  saveRoom: (roomId: string | null, unitId: string, body: Record<string, unknown>) => Promise<void>;
  saveBed: (bedId: string | null, roomId: string, body: Record<string, unknown>) => Promise<void>;
  /** Read once with the tree and shared by every room form, so opening an
   *  editor is not another round trip and every select shows the same
   *  list of types. */
  roomTypes: RoomType[];
  /** By bed id, for the same reason. The tree node carries a bed's label
   *  and counts but not its grades, and the form has to show what is
   *  stored rather than a blank the operator fills in blind. */
  beds: Record<string, Bed>;
  /** The unit profile registry, so the unit editor can offer the choices and
   *  the room editor can show what a room would inherit. */
  profiles: UnitProfile[];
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

  const [roomTypes, setRoomTypes] = useState<RoomType[]>([]);
  const [beds, setBeds] = useState<Record<string, Bed>>({});
  const [profiles, setProfiles] = useState<UnitProfile[]>([]);

  const reload = useCallback(async () => {
    setBusy(true);
    try {
      // Read together so a form opened a second later already has the
      // lists it needs, and every editor in the tree is looking at the
      // same snapshot of the registries.
      const [t, types, bedList, profileList] = await Promise.all([
        api.admin.structure(),
        api.admin.roomTypes(),
        api.admin.beds(),
        api.admin.unitProfiles(),
      ]);
      setTree(t);
      setRoomTypes(types);
      setBeds(Object.fromEntries(bedList.map((b) => [b.id, b])));
      setProfiles(profileList);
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
    async (kind: NodeWriteKind, nodeId: string | null, parentId: string, body: NodeInput) => {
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
        if (kind === 'room') {
          await api.admin.deleteRoom(node.id);
        } else if (kind === 'bed') {
          await api.admin.deleteBed(node.id);
        } else {
          await NODE_API[kind].remove(node.id);
        }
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

  const saveRoom = useCallback(
    async (roomId: string | null, unitId: string, body: Record<string, unknown>) => {
      if (busy) return;
      setBusy(true);
      setError(null);
      try {
        if (roomId) {
          await api.admin.updateRoom(roomId, body);
        } else {
          const created = await api.admin.createRoom({ ...body, parent_id: unitId });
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

  const saveBed = useCallback(
    async (bedId: string | null, roomId: string, body: Record<string, unknown>) => {
      if (busy) return;
      setBusy(true);
      setError(null);
      try {
        if (bedId) {
          await api.admin.updateBed(bedId, body);
        } else {
          await api.admin.createBed({ ...body, room_id: roomId });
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
    saveRoom,
    saveBed,
    roomTypes,
    beds,
    profiles,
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
              profiles={profiles}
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
  parentCapacity = null,
  parentProfile = null,
}: {
  ctx: RowCtx;
  node: StructureNode;
  kind: NodeKind;
  depth: number;
  /** The profile of the unit a room hangs from, so the room editor can show
   *  what an inherited attribute would resolve to. */
  parentProfile?: string | null;
  /** The room a bed stands in declares how many places it holds. The bed
   *  editor needs it to say "2 of 3" instead of letting the refusal come
   *  as a surprise from the server. */
  parentCapacity?: number | null;
}) {
  const { t } = useTranslation();
  const open = ctx.isOpen(node.id);
  const rowKey = editingKeyOf(kind, node.id, '');
  const hasChildren = node.children_nodes.length > 0;
  const childKind: NodeKind | null =
    kind === 'building'
      ? 'pole'
      : kind === 'pole'
        ? 'unit'
        : kind === 'unit'
          ? 'room'
          : kind === 'room'
            ? 'bed'
            : null;
  const indent = { paddingLeft: `calc(0.5rem + ${depth} * 1.2rem)` };

  // The count keys become the sentence the viewer reads, in their own
  // language, rather than a string the server wrote in ours.
  //
  // A bed is not counted with the levels above it, for two reasons. Its
  // `beds` count is itself — citing it as the thing that blocks deleting
  // the row is the row pointing at its own nose — and the tree's `stays`
  // count is live-only while the delete guard reads every stay the bed
  // ever had. So a discharged bed would refuse the button and explain it
  // with a number that reads zero. The bed cites the guard's own numbers.
  const bed = kind === 'bed' ? (ctx.beds[node.id] ?? null) : null;
  const blockers: string[] = [];
  if (kind === 'bed') {
    if (bed && bed.stay_history > 0) {
      blockers.push(t('admin.structure.nStayHistory', { count: bed.stay_history }));
    }
  } else {
    if (node.counts.children > 0) {
      blockers.push(t('admin.structure.nChildren', { count: node.counts.children }));
    }
    if (node.counts.beds > 0) blockers.push(t('admin.structure.nBeds', { count: node.counts.beds }));
    if (node.counts.stays > 0)
      blockers.push(t('admin.structure.nStays', { count: node.counts.stays }));
  }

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
        {kind === 'bed' ? (
          /* A leaf's own child count and bed count are noise — zero below
             it and one for itself. What a bed is worth knowing is who is
             in it now and who has ever been. */
          <>
            <span className="chip">
              {t('admin.structure.bedOccupiedNow', { count: bed?.occupied ?? 0 })}
            </span>
            <span className="chip">
              {t('admin.structure.nStayHistory', { count: bed?.stay_history ?? 0 })}
            </span>
          </>
        ) : (
          <>
            {/* A unit's children are its rooms; the payload has no separate room
                count, so the child count carries it. */}
            <span className="chip">
              {t('admin.structure.nChildren', { count: node.counts.children })}
            </span>
            <span className="chip">{t('admin.structure.nBeds', { count: node.counts.beds })}</span>
            <span className="chip">{t('admin.structure.nStays', { count: node.counts.stays })}</span>
          </>
        )}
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
              {t(ADD_LABEL[childKind])}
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
          {kind === 'room' ? (
            <RoomEditor
              room={node}
              roomTypes={ctx.roomTypes}
              defaults={profileDefaults(ctx.profiles, parentProfile)}
              busy={ctx.busy}
              onCancel={ctx.cancel}
              onSave={(body) => ctx.saveRoom(node.id, node.parent_id ?? '', body)}
            />
          ) : kind === 'bed' ? (
            <BedEditor
              bed={node}
              data={ctx.beds[node.id] ?? null}
              roomCapacity={parentCapacity}
              busy={ctx.busy}
              onCancel={ctx.cancel}
              onSave={(body) => ctx.saveBed(node.id, node.parent_id ?? '', body)}
            />
          ) : (
            <NodeEditor
              kind={kind}
              node={node}
              boot={ctx.boot} profiles={ctx.profiles}
              busy={ctx.busy}
              onCancel={ctx.cancel}
              onSave={(body) => ctx.save(kind, node.id, node.parent_id ?? '', body)}
            />
          )}
        </div>
      )}

      {open &&
        childKind &&
        node.children_nodes.map((c) => (
          <TreeRow
            key={c.id}
            ctx={ctx}
            node={c}
            kind={childKind}
            depth={depth + 1}
            parentCapacity={kind === 'room' ? node.capacity ?? null : null}
            parentProfile={kind === 'unit' ? node.profile_code ?? null : null}
          />
        ))}

      {open && childKind && !hasChildren && (
        <p className="muted" style={{ paddingLeft: `calc(1.7rem + ${depth} * 1.2rem)` }}>
          {t(EMPTY_LABEL[childKind])}
        </p>
      )}

      {/* The create form lands where the new child will land, so the level it
          is being added to is obvious while you are typing its name. */}
      {childKind && ctx.editingKey === editingKeyOf(childKind, null, node.id) && (
        <div className="struct-editor" style={{ marginLeft: `${(depth + 1) * 1.2}rem` }}>
          {childKind === 'room' ? (
            <RoomEditor
              room={null}
              roomTypes={ctx.roomTypes}
              defaults={profileDefaults(ctx.profiles, node.profile_code ?? null)}
              busy={ctx.busy}
              onCancel={ctx.cancel}
              onSave={(body) => ctx.saveRoom(null, node.id, body)}
            />
          ) : childKind === 'bed' ? (
            <BedEditor
              bed={null}
              data={null}
              roomCapacity={kind === 'room' ? node.capacity ?? null : null}
              busy={ctx.busy}
              onCancel={ctx.cancel}
              onSave={(body) => ctx.saveBed(null, node.id, body)}
            />
          ) : (
            <NodeEditor
              kind={childKind}
              node={null}
              boot={ctx.boot} profiles={ctx.profiles}
              busy={ctx.busy}
              onCancel={ctx.cancel}
              onSave={(body) => ctx.save(childKind, null, node.id, body)}
            />
          )}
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
  profiles,
  busy,
  onSave,
  onCancel,
}: {
  kind: EditKind;
  node: StructureNode | null;
  boot: Bootstrap;
  profiles: UnitProfile[];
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

            {/* The profile refines the hospital's defaults for this ward. It
                never changes a room that carries an explicit override, and the
                matcher never reads it — it reads the resolved attributes. */}
            <div className="filter-group">
              <label htmlFor={`struct-ed-profile-${kind}`}>
                {t('admin.structure.unitProfile')}
              </label>
              <select
                id={`struct-ed-profile-${kind}`}
                value={draft.profile}
                disabled={busy}
                onChange={(e) => setDraft({ ...draft, profile: e.target.value })}
              >
                {profiles
                  .filter((p) => p.is_active || p.code === draft.profile)
                  .map((p) => (
                    <option key={p.code} value={p.code}>
                      {localized(p.labels, i18n.language, p.code)}
                    </option>
                  ))}
              </select>
              <span className="muted">{t('admin.structure.unitProfileHint')}</span>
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
 * The room form.
 *
 * A room's label is its identifier — the ward says "CAR100" out loud and
 * the printed sticker carries the same string — so it is editable here but
 * the server holds it unique inside the unit. Capacity is the number the
 * bed layer is actually held to; the type only bounds what is allowed.
 * Both are shown because neither can be inferred from the other, and a
 * three-bed ward typed "chambre simple" is a sticker, not a type.
 */
/** The attribute defaults a room inherits from its unit's profile. */
function profileDefaults(
  profiles: UnitProfile[],
  code: string | null,
): Record<string, boolean> {
  const profile = profiles.find((p) => p.code === (code ?? 'general'));
  return profile?.attrs ?? {};
}

/** The attributes a room can override. `single` is derived from capacity. */
const ROOM_ATTRS = [
  'private_bath',
  'window',
  'quiet',
  'near_nurses_base',
  'accessible',
  'bariatric',
  'isolation',
  'monitored',
] as const;

function RoomEditor({
  room,
  roomTypes,
  defaults,
  busy,
  onSave,
  onCancel,
}: {
  room: StructureNode | null;
  roomTypes: RoomType[];
  /** The parent unit's profile defaults, so an inherited value can be shown. */
  defaults: Record<string, boolean>;
  busy: boolean;
  onSave: (body: Record<string, unknown>) => Promise<void>;
  onCancel: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [label, setLabel] = useState(room?.code ?? '');
  const [capacity, setCapacity] = useState(room?.capacity != null ? String(room.capacity) : '1');
  const [typeCode, setTypeCode] = useState(room?.type_code ?? '');
  const [active, setActive] = useState(room?.is_active ?? true);
  // `single` is absent on purpose: it follows the capacity, and offering it
  // here would let an operator mark a three-bed room as a single one.
  const [attrs, setAttrs] = useState<Record<string, boolean | null>>(() => {
    const raw = room?.attributes ?? {};
    const out: Record<string, boolean | null> = {};
    for (const a of ROOM_ATTRS) out[a] = raw[a] ?? null;
    return out;
  });

  const chosen = roomTypes.find((x) => x.code === typeCode) ?? null;
  const blank = !label.trim();
  const id = room?.id ?? 'new';

  return (
    <>
      <div className="menu-form-row">
        <div className="filter-group">
          <label htmlFor={`room-ed-label-${id}`}>{t('admin.structure.roomLabel')}</label>
          <input
            id={`room-ed-label-${id}`}
            type="text"
            value={label}
            placeholder={t('admin.structure.newRoomName')}
            disabled={busy}
            onChange={(e) => setLabel(e.target.value)}
          />
        </div>

        <div className="filter-group">
          <label htmlFor={`room-ed-cap-${id}`}>{t('admin.structure.capacity')}</label>
          <input
            id={`room-ed-cap-${id}`}
            type="number"
            min={1}
            value={capacity}
            disabled={busy}
            onChange={(e) => setCapacity(e.target.value)}
          />
          <span className="muted">{t('admin.structure.capacityHint')}</span>
        </div>

        <div className="filter-group">
          <label htmlFor={`room-ed-type-${id}`}>{t('admin.structure.roomType')}</label>
          <select
            id={`room-ed-type-${id}`}
            value={typeCode}
            disabled={busy}
            onChange={(e) => setTypeCode(e.target.value)}
          >
            <option value="">{t('admin.structure.none')}</option>
            {roomTypes
              .filter((x) => x.is_active || x.code === typeCode)
              .map((x) => (
                <option key={x.code} value={x.code}>
                  {localized(x.labels, i18n.language, x.code)}
                </option>
              ))}
          </select>
          {chosen && (
            <span className="muted">
              {t('admin.structure.typeRange', { min: chosen.min_beds, max: chosen.max_beds })}
            </span>
          )}
        </div>

        <div className="filter-group">
          <label htmlFor={`room-ed-active-${id}`}>{t('admin.structure.active')}</label>
          <span className="filter-check">
            <input
              id={`room-ed-active-${id}`}
              type="checkbox"
              checked={active}
              disabled={busy}
              onChange={(e) => setActive(e.target.checked)}
            />
          </span>
        </div>
      </div>

      {/* Attribute overrides. "Hérité" shows what the room would get from its
          unit's profile, so the operator can tell "not set" from "set to no" —
          the difference the server needs to resolve inheritance. */}
      <div className="filter-group" style={{ marginTop: '0.8rem' }}>
        <label>{t('admin.structure.roomAttributes')}</label>
        <span className="muted">{t('admin.structure.roomAttributesHint')}</span>
        <div className="row wrap" style={{ marginTop: '0.4rem' }}>
          {ROOM_ATTRS.map((a) => {
            const inherited = !!defaults[a];
            return (
              <label key={a} className="struct-attr" style={{ minWidth: '15rem' }}>
                <span>{t(`roomAttr.${a}`)}</span>
                <select
                  value={attrs[a] === null ? 'inherit' : attrs[a] ? 'yes' : 'no'}
                  disabled={busy}
                  onChange={(e) => {
                    const v = e.target.value;
                    setAttrs((prev) => ({
                      ...prev,
                      [a]: v === 'inherit' ? null : v === 'yes',
                    }));
                  }}
                >
                  <option value="inherit">
                    {t('admin.structure.attrInherit', {
                      value: inherited
                        ? t('admin.structure.attrYes')
                        : t('admin.structure.attrNo'),
                    })}
                  </option>
                  <option value="yes">{t('admin.structure.attrYes')}</option>
                  <option value="no">{t('admin.structure.attrNo')}</option>
                </select>
              </label>
            );
          })}
        </div>
      </div>

      <div className="row" style={{ marginTop: '0.8rem' }}>
        <button
          type="button"
          className="primary"
          disabled={busy || blank}
          onClick={() =>
            void onSave({
              name: label.trim(),
              capacity: capacity === '' ? null : Number(capacity),
              type_code: typeCode || null,
              is_active: active,
              attributes: attrs,
            })
          }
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
 * The bed form.
 *
 * Creating is two mutually exclusive shapes rather than one form where a
 * label and a count can both be filled: "four beds, the first called X"
 * and "one bed called X plus four more" are different requests, so the
 * screen makes the operator pick one and the server refuses the pair.
 *
 * The grade is three-state on purpose. A manual grade bypasses everything
 * the room's attributes compute, and the thing a new admin most needs to
 * undo is an override somebody put in years ago and never explained. So
 * "back to computed" is an explicit choice here, not an empty box that
 * could mean either — and leaving the control alone never sends anything,
 * so an untouched field cannot become a write.
 */
function BedEditor({
  bed,
  data,
  roomCapacity,
  busy,
  onSave,
  onCancel,
}: {
  bed: StructureNode | null;
  /** The bed's own row, grades included. The tree node carries labels and
   *  counts but not the grade pair, and the editor must prefill from what
   *  is stored rather than write a number it made up. */
  data: Bed | null;
  roomCapacity: number | null;
  busy: boolean;
  onSave: (body: Record<string, unknown>) => Promise<void>;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const creating = bed === null;
  const [mode, setMode] = useState<'label' | 'count'>('label');
  const [label, setLabel] = useState(bed?.code ?? '');
  const [count, setCount] = useState('1');
  const [adjust, setAdjust] = useState(data ? String(data.grade_adjust) : '0');
  const hadOverride = data?.grade_override != null;
  const [useOverride, setUseOverride] = useState(hadOverride);
  const [overrideVal, setOverrideVal] = useState(
    data?.grade_override != null ? String(data.grade_override) : '3',
  );
  const [active, setActive] = useState(bed?.is_active ?? true);

  const id = bed?.id ?? 'new';
  const overrideBad =
    useOverride && (overrideVal === '' || Number(overrideVal) < 1 || Number(overrideVal) > 5);
  const targetBad = creating && mode === 'label' ? !label.trim() : creating && Number(count) < 1;
  // Switching a bed off while someone is booked into it breaks a promise
  // that has already been made out loud, so the switch is held against
  // that one direction rather than the refusal left to arrive after the
  // click. Switching a retired bed back on stays free.
  const booked = (bed?.counts.stays ?? 0) > 0;

  const body = () => {
    const out: Record<string, unknown> = { is_active: active };
    if (creating) {
      if (mode === 'label') out.label = label.trim();
      else out.count = Number(count);
    } else if (label.trim()) {
      out.label = label.trim();
    }
    if (adjust !== '') out.grade_adjust = Number(adjust);
    if (useOverride) out.grade_override = Number(overrideVal);
    else if (hadOverride) out.grade_override = null;
    return out;
  };

  return (
    <>
      {creating && (
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor={`bed-ed-mode-${id}`}>{t('admin.structure.bedMode')}</label>
            <select
              id={`bed-ed-mode-${id}`}
              value={mode}
              disabled={busy}
              onChange={(e) => setMode(e.target.value as 'label' | 'count')}
            >
              <option value="label">{t('admin.structure.bedModeLabel')}</option>
              <option value="count">{t('admin.structure.bedModeCount')}</option>
            </select>
            <span className="muted">
              {t('admin.structure.bedInRoom', {
                room: data?.room_label ?? '',
                capacity: roomCapacity ?? '?',
              })}
            </span>
          </div>
          {mode === 'label' ? (
            <div className="filter-group">
              <label htmlFor={`bed-ed-label-${id}`}>{t('admin.structure.bedLabel')}</label>
              <input
                id={`bed-ed-label-${id}`}
                type="text"
                value={label}
                placeholder={t('admin.structure.newBedName')}
                disabled={busy}
                onChange={(e) => setLabel(e.target.value)}
              />
            </div>
          ) : (
            <div className="filter-group">
              <label htmlFor={`bed-ed-count-${id}`}>{t('admin.structure.bedCount')}</label>
              <input
                id={`bed-ed-count-${id}`}
                type="number"
                min={1}
                value={count}
                disabled={busy}
                onChange={(e) => setCount(e.target.value)}
              />
            </div>
          )}
        </div>
      )}

      {!creating && (
        <div className="menu-form-row">
          <div className="filter-group">
            <label htmlFor={`bed-ed-label-${id}`}>{t('admin.structure.bedLabel')}</label>
            <input
              id={`bed-ed-label-${id}`}
              type="text"
              value={label}
              disabled={busy}
              onChange={(e) => setLabel(e.target.value)}
            />
          </div>
        </div>
      )}

      <div className="menu-form-row">
        <div className="filter-group">
          <label htmlFor={`bed-ed-adjust-${id}`}>{t('admin.structure.gradeAdjust')}</label>
          <input
            id={`bed-ed-adjust-${id}`}
            type="number"
            value={adjust}
            disabled={busy}
            onChange={(e) => setAdjust(e.target.value)}
          />
          <span className="muted">{t('admin.structure.gradeAdjustHint')}</span>
        </div>

        <div className="filter-group">
          <label htmlFor={`bed-ed-ovr-${id}`}>{t('admin.structure.gradeOverride')}</label>
          <span className="filter-check">
            <input
              id={`bed-ed-ovr-${id}`}
              type="checkbox"
              checked={useOverride}
              disabled={busy}
              onChange={(e) => setUseOverride(e.target.checked)}
            />
          </span>
          {useOverride ? (
            <input
              type="number"
              min={1}
              max={5}
              value={overrideVal}
              disabled={busy}
              onChange={(e) => setOverrideVal(e.target.value)}
              style={{ marginLeft: '0.4rem', width: '4.5rem' }}
              aria-label={t('admin.structure.gradeOverride')}
            />
          ) : (
            <span className="muted" style={{ marginLeft: '0.4rem' }}>
              {t('admin.structure.gradeComputed')}
            </span>
          )}
          <span className="muted">{t('admin.structure.gradeOverrideHint')}</span>
          {overrideBad && <span className="error-text">{t('admin.structure.gradeRange')}</span>}
        </div>

        <div className="filter-group">
          <label htmlFor={`bed-ed-active-${id}`}>{t('admin.structure.active')}</label>
          <span className="filter-check">
            <input
              id={`bed-ed-active-${id}`}
              type="checkbox"
              checked={active}
              disabled={busy || (active && booked)}
              title={active && booked ? t('admin.structure.bedBooked') : undefined}
              onChange={(e) => setActive(e.target.checked)}
            />
          </span>
        </div>
      </div>

      <div className="row" style={{ marginTop: '0.8rem' }}>
        <button
          type="button"
          className="primary"
          disabled={busy || overrideBad || targetBad}
          onClick={() => void onSave(body())}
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
                          boot={ctx.boot} profiles={ctx.profiles}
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
            boot={ctx.boot} profiles={ctx.profiles}
            busy={ctx.busy}
            onCancel={ctx.cancel}
            onSave={(body) => ctx.save('specialty', null, '', body)}
          />
        </div>
      )}
    </div>
  );
}
