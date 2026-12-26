/** Shapes returned by the API. Mirrors the Rust view models. */

export type BedState =
  | 'free'
  | 'occupied'
  | 'reserved'
  | 'cleaning'
  | 'blocked'
  | 'buffered'
  | 'out_of_service';

export type Severity = 'info' | 'warn' | 'approval' | 'block';

/** One row of the module axis: this user's role inside one module. */
export interface ModuleGrant {
  module_id: string;
  role: string;
  unit_scope: string[];
}

export interface CurrentUser {
  id: string;
  username: string;
  display_name: string;
  role: 'admin' | 'bed_manager' | 'unit_coordinator' | 'viewer';
  locale: string;
  unit_scope: string[];
  /** The non-linear axis. Empty for someone who only has the base ladder. */
  module_access: ModuleGrant[];
  /**
   * Whether this account may export at all. Drives whether the export surface
   * is shown; the server enforces the same rule on every call regardless, so
   * this is presentation, never the control.
   */
  export_allowed: boolean;
  /**
   * Re-issued by `/api/auth/me` so a reload or a fresh tab can recover the
   * CSRF token from the session it already holds. Absent on responses that do
   * not hand one out.
   */
  csrf_token?: string;
}

/** A module's declaration, as the backend registry ships it. */
export interface ModuleDef {
  id: string;
  label_key: string;
  icon: string;
  default_path: string;
  wall_path: string | null;
  /** Event topic prefixes this module owns. */
  event_topics: string[];
  min_role: string;
  grant_required: boolean;
  available: boolean;
  nav: ModuleNavItem[];
}

export interface ModuleNavItem {
  path: string;
  label_key: string;
  icon: string;
  min_role: string;
}

/** A module as one particular user sees it. */
export interface ModuleView extends ModuleDef {
  accessible: boolean;
  granted_role: string | null;
  /** Accessible *and* built — the only combination to link to. */
  openable: boolean;
}

export interface Band {
  id: string;
  code: string;
  min_age: number;
  max_age: number | null;
  color: string;
  icon: string;
  sort_order: number;
  labels: Record<string, string>;
}

/**
 * What hangs off a structure node. The categories come back separately
 * rather than as one "in use" flag so the UI can name what blocks a
 * deletion in the viewer's own language.
 */
export interface NodeCounts {
  /** Direct children: poles under a building, units under a pole, rooms under a unit. */
  children: number;
  beds: number;
  stays: number;
  /** Units naming this specialty, as primary or as an allowed overflow. */
  unit_links: number;
}

/** One node of the hospital tree, or one specialty. */
export interface StructureNode {
  id: string;
  code: string;
  name: string;
  sort_order: number;
  is_active: boolean;
  counts: NodeCounts;
  /** False while anything hangs off the node. */
  deletable: boolean;
  color?: string | null;
  parent_id?: string | null;
  primary_specialty_id?: string | null;
  allowed_overflow_specialty_ids?: string[];
  allowed_band_codes?: string[] | null;
  labels?: Record<string, string>;
  /** Rooms only: how many places the room declares. The bed layer is held
   *  to this, so the editor has to be able to show it. */
  capacity?: number | null;
  /** Rooms only: the room type code, `null` for an untyped room. */
  type_code?: string | null;
  /** Units only: the profile that refines the hospital defaults for this ward. */
  profile_code?: string | null;
  /** Rooms only: raw attribute overrides. `null` means "inherit the unit". */
  attributes?: Record<string, boolean | null> | null;
  children_nodes: StructureNode[];
}

export interface StructureTree {
  hospital: StructureNode;
  specialties: StructureNode[];
}

/**
 * The write shape for every level. `code` is read on create and ignored
 * afterwards — a code is an identifier, not a label.
 */
export interface NodeInput {
  code?: string;
  name: string;
  parent_id?: string | null;
  color?: string | null;
  sort_order?: number | null;
  is_active?: boolean | null;
  primary_specialty_id?: string | null;
  allowed_overflow_specialty_ids?: string[] | null;
  allowed_band_codes?: string[] | null;
  /** Units only: the profile that refines the hospital defaults. */
  profile_code?: string | null;
  labels?: Record<string, string> | null;
}

/**
 * A reason a bed can be taken out of circulation.
 *
 * The registry is the human half of a block. `bed_blocks.kind` stays a closed
 * technical enum the hygiene and materiel modules drive; this is what the
 * operator reads and what a report can group on.
 */
export interface BlockReason {
  id: string;
  code: string;
  color: string;
  sort_order: number;
  is_active: boolean;
  labels: Record<string, string>;
  /** Blocks carrying this code in the last 90 days. */
  usage: number;
  deletable: boolean;
}

/** A block as the ward reads it. */
export interface BlockRow {
  id: string;
  bed_id: string;
  bed_label: string;
  room_label: string;
  unit_id: string;
  unit_name: string;
  kind: string;
  reason_code: string | null;
  /** Resolved server-side: fr, then en, then the bare code. */
  reason_label: string | null;
  reason_note: string | null;
  starts_at: string;
  ends_at: string | null;
  created_by: string | null;
  created_by_name: string | null;
  /** Computed server-side: admin, or the person who placed it. */
  can_lift: boolean;
}

/**
 * A class of room. `min_beds`/`max_beds` are what make the type mean
 * something: the server refuses a room whose capacity falls outside them, so
 * the label and the number cannot drift apart.
 */
export interface RoomType {
  id: string;
  code: string;
  min_beds: number;
  max_beds: number;
  grade_delta: number;
  color: string;
  sort_order: number;
  is_active: boolean;
  labels: Record<string, string>;
  rooms_using: number;
  deletable: boolean;
}

/**
 * A unit profile: the layer between the hospital's defaults and a room.
 *
 * `attrs` are the defaults the profile contributes; a room inherits them
 * unless it carries its own override. The engine never reads the profile —
 * it reads the resolved room attributes — so this is configuration, not a
 * second placement rulebook.
 */
export interface UnitProfile {
  code: string;
  attrs: Record<string, boolean>;
  /** The matching policy, as stored. Partial on a non-general profile: the
   *  missing keys are inherited from `general`. */
  policy: PlacementPolicyView;
  is_active: boolean;
  labels: Record<string, string>;
  sort_order: number;
  units_using: number;
  deletable: boolean;
}

/** The scoring coefficients the engine uses. Mirrors pm-core's ScoreWeights. */
export interface ScoreWeightsView {
  same_unit: number;
  same_pole: number;
  primary_specialty: number;
  overflow: number;
  grade_surplus: number;
  grade_surplus_cap: number;
  band_allowed: number;
  no_mixed_bands: number;
  move_penalty: number;
}

/**
 * A ward's matching policy.
 *
 * `escalate` raises a check's severity and `ignore` drops warnings; neither can
 * soften a hard block. A profile may tighten, never loosen.
 */
export interface PlacementPolicyView {
  weights?: Partial<ScoreWeightsView>;
  escalate?: Record<string, 'info' | 'warn' | 'approval' | 'block'>;
  ignore?: string[];
}

/**
 * One physical bed in a room.
 *
 * `grade_override` is the manual grade that bypasses whatever the room's
 * attributes compute: `null` means "computed", and the editor has to be
 * able to put it back to null — an override left by someone who has since
 * gone is exactly what a new admin needs to undo. `grade_adjust` is only a
 * nudge on top of the computation, so the two are not interchangeable.
 */
export interface Bed {
  id: string;
  room_id: string;
  room_label: string;
  label: string;
  grade_adjust: number;
  grade_override: number | null;
  is_active: boolean;
  /** Planned or active stays right now. */
  occupied: number;
  /** Every stay this bed has ever had. This, not `occupied`, is what makes
   *  it undeletable — so it is what the refusal has to cite. */
  stay_history: number;
}

export interface Specialty {
  id: string;  code: string;
  color: string;
  sort_order: number;
  labels: Record<string, string>;
}

export interface ProfileTag {
  code: string;
  icon: string;
  sort_order: number;
  labels: Record<string, string>;
}

export interface CompatRule {
  existing: string;
  incoming: string;
  verdict: 'ok' | 'warn' | 'block';
}

/**
 * Branding, served unauthenticated so the login screen can be branded
 * before a token exists. `colors` keys are CSS custom-property names with
 * the `--` stripped and dashes written as underscores (`bed_free`).
 */
export interface Branding {
  name_override?: string | null;
  tagline_override?: string | null;
  logo?: string | null;
  colors: Record<string, string>;
  version: number;
}

/** The scalar operating knobs. Absent means "inherit from the layer above". */
export interface Policy {
  cleaning_minutes?: number | null;
  visits_grace_minutes?: number | null;
  rentals_overdue_grace_days?: number | null;
  unmapped_verdict?: string | null;
  overflow_allowed?: boolean | null;
}

export interface EffectivePolicy {
  cleaning_minutes: number;
  visits_grace_minutes: number;
  rentals_overdue_grace_days: number;
  unmapped_verdict: string;
  overflow_allowed: boolean;
}

export interface CompatOverride {
  existing_tag: string;
  incoming_tag: string;
  verdict: string;
  reason: string;
  updated_by: string | null;
  updated_at: string;
}

/** An override a hard floor refused. Surfaced so nobody believes a rule that
 *  is not actually running. */
export interface ClampedNote {
  existing_tag: string;
  incoming_tag: string;
  asked: string;
  floor: string;
}

export interface UnitPolicyView {
  unit_id: string;
  unit_name: string;
  overrides: Policy;
  effective: EffectivePolicy;
  compat: CompatOverride[];
  clamped: ClampedNote[];
}

export interface PolicyView {
  defaults: EffectivePolicy;
  global: Policy;
  global_effective: EffectivePolicy;
  units: UnitPolicyView[];
}

export interface Bootstrap {
  hospital: { id: string; code: string; name: string; timezone: string } | null;  buildings: { id: string; code: string; name: string }[];
  poles: { id: string; building_id: string; code: string; name: string; color: string | null }[];
  units: Unit[];
  specialties: Specialty[];
  bands: Band[];
  profile_tags: ProfileTag[];
  compatibility: CompatRule[];
  /** The module registry, annotated with this user's standing in each. */
  modules: ModuleView[];
  user: CurrentUser;
}

export interface Unit {
  id: string;
  pole_id: string;
  code: string;
  name: string;
  primary_specialty_id: string | null;
  allowed_overflow_specialty_ids: string[];
  allowed_band_codes: string[] | null;
}

export interface PatientChip {
  id: string;
  display: string;
  initials: string;
  sex: 'female' | 'male' | 'other';
  age: number;
  band_code: string | null;
  band_color: string | null;
  specialty_id: string | null;
  specialty_color: string | null;
  specialty_code: string | null;
  profile_tags: string[];
  move_count: number;
  is_overflow: boolean;
  companion_relation: string | null;
  companion_sex: 'female' | 'male' | 'other' | null;
  companion_overnight: boolean;
}

export interface MovementBadge {
  kind: string;
  scheduled_at: string;
  direction: 'in' | 'out';
}

export interface BedTile {
  bed_id: string;
  label: string;
  state: BedState;
  grade: number;
  patient: PatientChip | null;
  flags: string[];
  movements: MovementBadge[];
}

export interface RoomBoard {
  room_id: string;
  label: string;
  capacity: number;
  gender_policy: 'same_sex' | 'any' | 'female_only' | 'male_only';
  beds: BedTile[];
}

export interface Totals {
  total: number;
  free: number;
  occupied: number;
  reserved: number;
  cleaning: number;
  blocked: number;
  buffer: number;
  out_of_service: number;
}

export interface UnitBoard {
  unit_id: string;
  code: string;
  name: string;
  primary_specialty_id: string | null;
  rooms: RoomBoard[];
  totals: Totals;
}

export interface Cockpit {
  at: string;
  boards: UnitBoard[];
  totals: Totals;
  /** Computed server-side so every screen uses the same denominator. */
  occupancy_rate: number;
}

export interface CheckView {
  code: string;
  severity: Severity;
  i18n_key: string;
  params: [string, string][];
  override_role: string | null;
}

export interface Evaluation {
  allowed: boolean;
  needs_acknowledgement: string[];
  forbidden: string[];
  checks: CheckView[];
}

/**
 * How a patient moves, least supported first. Mirrors `pm_core::mobility` —
 * the order is the meaning, so a stretcher patient cannot be put in a vehicle
 * that only carries seated ones.
 */
export type MobilityLevel =
  | 'autonomous'
  | 'walking_aid'
  | 'wheelchair'
  | 'stretcher'
  | 'bed_transfer';

export interface PatientView {
  id: string;
  external_ref: string;
  first_name: string;
  last_name: string;
  sex: 'female' | 'male' | 'other';
  birth_date: string;
  age: number;
  band_code: string | null;
  band_label: string | null;
  specialty_id: string | null;
  /**
   * Ordered mobility scale. See `mobility.ts` for the order and what each
   * level implies for transport and room access.
   */
  mobility_level: MobilityLevel;
  profile_tags: string[];
  phone: string | null;
  notes: string | null;
  current_bed: string | null;
}

export interface StayView {
  id: string;
  patient_id: string;
  patient_name: string;
  bed_id: string;
  unit_id: string;
  status: 'planned' | 'active' | 'completed' | 'cancelled';
  planned_start: string;
  planned_end: string | null;
  grade_required: number;
  grade_current: number;
  move_count: number;
  is_overflow: boolean;
  /**
   * The Accompagnant pattern, read straight off the stay. Downstream modules
   * (meals, transport seats) derive from this rather than asking again, so the
   * ward and the kitchen cannot disagree about who is sleeping in the room.
   */
  companion_relation: string | null;
  companion_overnight: boolean;
}

export interface AvailableBed {
  bed_id: string;
  bed_label: string;
  room_id: string;
  room_label: string;
  room_capacity: number;
  unit_id: string;
  unit_name: string;
  grade: number;
  frees_at: string | null;
}

export interface PlanningRow {
  bed_id: string;
  bed_label: string;
  room_label: string;
  unit_id: string;
  unit_name: string;
  grade: number;
  cells: { day: string; state: BedState; patient: string | null }[];
}

export interface PlanningResponse {
  from: string;
  days: number;
  rows: PlanningRow[];
}

export interface UnitAvailability {
  unit_id: string;
  unit_name: string;
  free_count: number;
}

export interface AvailabilityResponse {
  from: string;
  to: string;
  results: AvailableBed[];
  by_unit: UnitAvailability[];
}

/**
 * D0 — forward capacity. A view over Lits, not a module: every number here is
 * the same bed-state derivation the cockpit uses, evaluated at a future instant.
 */
export interface ForecastUnit {
  unit_id: string;
  unit_name: string;
  total: number;
  free: number;
  occupied: number;
  reserved: number;
  cleaning: number;
  blocked: number;
  buffered: number;
  out_of_service: number;
  /** Held with no end on the calendar, so it will not free on its own. */
  never_frees: number;
}

export interface ForecastDay {
  date: string;
  /** Monday = 0, matching `visiting_hours.day_of_week`. */
  weekday: number;
  instant: string;
  is_today: boolean;
  units: ForecastUnit[];
  total_beds: number;
  total_free: number;
}

export interface StuckBed {
  bed_id: string;
  bed_label: string;
  room_label: string;
  unit_id: string;
  unit_name: string;
  state: string;
  /** `open_stay` | `open_block` — which calendar-less hold this is. */
  cause: string;
}

export interface ForecastResponse {
  /** The zone every day below is spoken in. Shown in the UI, not assumed. */
  timezone: string;
  at_hour: number;
  horizon_start: string;
  horizon_end: string;
  days: ForecastDay[];
  stuck: StuckBed[];
}

export interface BedRequest {
  id: string;
  requester: string;
  origin_unit_id: string;
  patient_id: string;
  patient_name: string;
  required_grade: number;
  needed_at: string;
  needed_until: string | null;
  reason: string | null;
  status: string;
  due_at: string | null;
  overdue: boolean;
  /** Room attributes the bed must have, e.g. ["accessible", "quiet"]. */
  required_attrs: string[];
  /** Attribute -> points when the room has it. Never a penalty when absent. */
  preferred_attrs: Record<string, number>;
  /** The market preset this came in under. A label; the engine never reads it. */
  preset_code: string | null;
  proposals: {
    id: string;
    bed_id: string;
    bed_label: string;
    unit_name: string;
    grade: number;
    score: number;
    /** Still assignable for this window, judged now rather than at proposal. */
    available: boolean;
    /** The current checks behind `available`. */
    checks: CheckView[];
  }[];
}

/** One thing that would have to give for a bed to become available. */
export interface RelaxItem {
  /** `attribute` = the request demanded it; `check` = a hospital rule. */
  kind: 'attribute' | 'check';
  name: string;
  role: string;
}

/** Beds a named decision would admit. */
export interface UnblockView {
  /** Everything that must give at once. Relaxing one of two does not admit the bed. */
  relax: RelaxItem[];
  count: number;
  /** True when the requester could do this themselves by editing the request. */
  is_attributes: boolean;
}

/** One binding reason, counted across beds. */
export interface ExclusionGroup {
  code: string;
  count: number;
  severity: 'info' | 'warn' | 'approval' | 'block';
  /** Who could wave it away. `null` is a physical wall. */
  override_role: string | null;
  /** The missing feature when the code is `attribute_missing`. */
  subject: string | null;
}

/** Why the ranked list is the size it is. */
export interface RequestBreakdown {
  evaluated: number;
  passing: number;
  excluded: ExclusionGroup[];
  unblock: UnblockView[];
  earliest_release: string | null;
}

/** What a ranking run reports back. */
export interface ProposeResult {
  proposals: number;
  breakdown: RequestBreakdown;
}

/** One bed in the offer list, with the characteristics a request is matched on. */
export interface SupplyBed {
  bed_id: string;
  bed_label: string;
  room_id: string;
  room_label: string;
  unit_id: string;
  unit_name: string;
  grade: number;
  attributes: Record<string, boolean>;
  state: string;
  assignable: boolean;
  blocking: string[];
}

export interface SupplyResponse {
  timezone: string;
  from: string;
  until: string | null;
  /** `instant` = free right now; `window` = free for the whole interval. */
  mode: 'instant' | 'window';
  beds: SupplyBed[];
  /**
   * Feature -> how many assignable beds this filter alone is hiding. A room
   * counts against one feature only when that is the single one it lacks.
   */
  near_miss: Record<string, number>;
}

// ---------------------------------------------------------------------------
// Hygiène / housekeeping
// ---------------------------------------------------------------------------

/** One line of a housekeeping checklist, as the crew sees it before a job. */
export interface HkChecklistItem {
  code: string;
  label: string;
  required: boolean;
  sort_order: number;
}

/**
 * The states a turnover can be in.
 *
 * No `inspected`: the module's rule is that a bed becomes free *at*
 * inspection, so a passing inspection lands on `released` in the same call
 * and a job never sits in between. The `inspected_at` / `inspected_by`
 * columns below are still real — they record who signed, not a state.
 */
export type HkTurnoverState =
  | 'dirty'
  | 'in_progress'
  | 'cleaned'
  | 'released'
  | 'aborted';

/** A checklist line against one actual turnover, with who ticked it and when. */
export interface HkCheck {
  code: string;
  label: string;
  required: boolean;
  checked: boolean;
  checked_by: string | null;
  checked_at: string | null;
}

export interface HkTurnover {
  id: string;
  room_id: string;
  room_label: string;
  unit_id: string;
  unit_name: string;
  /** Null means the whole room is being turned over, not one bed. */
  bed_id: string | null;
  bed_label: string | null;
  kind: 'standard' | 'terminal' | 'discharge' | 'scheduled';
  state: HkTurnoverState;
  departed_patient: string | null;
  started_at: string | null;
  cleaned_at: string | null;
  inspected_at: string | null;
  inspected_by: string | null;
  released_at: string | null;
  note: string | null;
  checks: HkCheck[];
  /**
   * Required items still unticked. The server refuses sign-off and release while
   * this is non-zero, so the badge and the refusal are the same number.
   */
  outstanding: number;
}

/**
 * Per-unit counts by state — the whole payload of the housekeeping wall.
 *
 * The buckets are the pipeline a job walks, not the database's state column:
 * `awaiting_inspection` is what the crew records as `cleaned`, because the
 * crew finishing and the bed being free are two different moments and the
 * supervisor owns the second one.
 */
export interface HkUnitBoard {
  unit_id: string;
  name: string;
  dirty: number;
  in_progress: number;
  /** Cleaned by the crew, not signed off. The bed is still under lock. */
  awaiting_inspection: number;
  /** Signed off and handed back, since the hospital's midnight. */
  released: number;
}

// ---------------------------------------------------------------------------
// Matériel & maintenance
// ---------------------------------------------------------------------------

/**
 * A physical thing. Note `location` is computed server-side, resolved *through*
 * the bed when there is one — the asset never stores a copy of where its bed is,
 * so moving the bed cannot leave the register lying about where the kit sits.
 */
export interface Asset {
  id: string;
  kind: string;
  label: string;
  serial: string | null;
  vendor: string | null;
  model: string | null;
  purchase_date: string | null;
  status: AssetStatus;
  bed_id: string | null;
  unit_id: string | null;
  room_id: string | null;
  location: string;
  rentable: boolean;
  notes: string | null;
  open_orders: number;
}

/**
 * The five the database CHECK constraint allows.
 *
 * This used to say `in_service | maintenance | retired`, and `maintenance`
 * is a status nothing ever writes. The consequence was visible: the
 * register's status filter returned nothing for it, its count sat at zero
 * forever, and the three real statuses the server can actually put an asset
 * into — `out_of_service`, `in_repair`, `loaned` — had no label at all and
 * rendered as the raw i18n key on every row.
 */
export type AssetStatus =
  | 'in_service'
  | 'out_of_service'
  | 'in_repair'
  | 'retired'
  | 'loaned';

export type WorkOrderStatus = 'open' | 'in_progress' | 'blocked' | 'done' | 'cancelled';

export interface WorkOrder {
  id: string;
  title: string;
  detail: string | null;
  kind: 'corrective' | 'preventive' | 'inspection';
  priority: 'low' | 'medium' | 'high' | 'urgent';
  status: WorkOrderStatus;
  asset_id: string | null;
  asset_label: string | null;
  asset_kind: string | null;
  /** Free-text target when the job is not against a registered asset. */
  target_label: string | null;
  unit_id: string | null;
  unit_name: string | null;
  bed_id: string | null;
  bed_label: string | null;
  reported_by: string | null;
  assigned_to: string | null;
  assigned_name: string | null;
  due_at: string | null;
  overdue: boolean;
  started_at: string | null;
  closed_at: string | null;
  created_at: string;
}

/**
 * A photo attached to a maintenance order.
 *
 * `stored_name` is generated server-side and is the only thing that can be
 * used to fetch the bytes; `original_name` is what the phone called it, kept
 * as a hint for whoever reads the order.
 */
export interface WorkOrderPhoto {
  id: string;
  stored_name: string;
  original_name: string;
  content_type: string;
  byte_size: number;
  width: number | null;
  height: number | null;
  caption: string | null;
  uploaded_by: string | null;
  created_at: string;
}

/**
 * A recurring maintenance plan. `covers` is how many live assets match it, so
 * someone can see the blast radius of a plan before running it.
 */
export interface MaintenancePlan {
  id: string;
  title: string;
  asset_kind: string;
  asset_id: string | null;
  interval_days: number;
  last_done_at: string | null;
  next_due_at: string;
  assign_role: string | null;
  is_active: boolean;
  due_now: boolean;
  covers: number;
}

// ---------------------------------------------------------------------------
// Repas / catering
// ---------------------------------------------------------------------------

export type Meal = 'breakfast' | 'lunch' | 'dinner' | 'supper';

/** One of the choices a menu offers, e.g. `{code:'vegetarian', label:'Végétarien'}`. */
export interface MenuOption {
  code: string;
  label: string;
}

/** A menu is per unit, per day, per meal. */
export interface MealMenu {
  id: string;
  menu_date: string;
  meal: Meal;
  unit_id: string;
  unit_name: string;
  title: string;
  /**
   * Shipped as JSONB because the number of choices varies by unit and day; a
   * fixed set of option columns would be wrong for half the hospital.
   */
  options: MenuOption[];
  /** A retired menu is off the ward screens but keeps its orders' history. */
  is_active: boolean;
  ordered: number;
}

export interface MealOrder {
  id: string;
  stay_id: string;
  patient_id: string;
  patient_name: string;
  unit_id: string | null;
  unit_name: string | null;
  room_label: string | null;
  bed_label: string | null;
  order_date: string;
  meal: Meal;
  option_code: string | null;
  note: string | null;
  /**
   * Derived from the stay's companion flag, never asked again. A companion meal
   * is a consequence of who is sleeping in the room, not a separate decision.
   */
  companion: boolean;
  status: 'pending' | 'prepared' | 'delivered' | 'cancelled' | string;
}

/** One unit's line on the kitchen print-out. */
export interface KitchenUnit {
  unit_id: string | null;
  name: string;
  meal: string;
  trays: number;
  pending: number;
  prepared: number;
  options: { code: string; count: number }[];
}

// ---------------------------------------------------------------------------
// Transports
// ---------------------------------------------------------------------------

export type TransportKind =
  | 'internal'
  | 'inter_hospital'
  | 'imaging'
  | 'dialysis'
  | 'discharge';

export type TransportStatus =
  | 'requested'
  | 'scheduled'
  | 'en_route'
  | 'done'
  | 'cancelled'
  | 'no_show';

/**
 * A transport request. `minutes_to_pickup` is computed server-side and is the
 * field the whole module turns on: a dispatcher reads the sign before they
 * read the number.
 */
export interface TransportRequest {
  id: string;
  stay_id: string | null;
  patient_id: string;
  patient_name: string;
  kind: TransportKind;
  reason: string | null;
  scheduled_at: string;
  from_unit_id: string | null;
  from_unit: string | null;
  to_unit_id: string | null;
  to_unit: string | null;
  /** For a destination that is not one of our units. */
  destination: string | null;
  /**
   * Snapshot of the patient's mobility when the request was raised. Deliberately
   * not read through to the patient: a request must keep saying what the crew
   * was told to prepare for, even after the patient's level changes.
   */
  mobility_level: MobilityLevel;
  needs_wheelchair: boolean;
  /**
   * Seats the companion party needs, derived from the Accompagnant pattern
   * rather than typed in by the dispatcher.
   */
  companion_seats: number;
  status: TransportStatus;
  vehicle_id: string | null;
  vehicle_label: string | null;
  crew_user_id: string | null;
  crew_name: string | null;
  completed_at: string | null;
  created_at: string;
  minutes_to_pickup: number;
  late: boolean;
}

export interface VehicleLoad {
  id: string;
  label: string;
  kind: string;
  seats: number;
  /**
   * Active runs still ahead (`scheduled` + `en_route`). Both `/vehicles` and
   * `/board` compute it the same way on purpose — a word that means two
   * things in one module is worse than a word nobody uses.
   */
  runs: number;
  /** Absent on the board's fleet strip, present on the register. */
  is_active?: boolean;
}

export interface TransportBoard {
  unscheduled: TransportRequest[];
  scheduled: TransportRequest[];
  en_route: TransportRequest[];
  late: TransportRequest[];
  vehicles: VehicleLoad[];
}

// ---------------------------------------------------------------------------
// Services
// ---------------------------------------------------------------------------

export type BookingStatus = 'booked' | 'confirmed' | 'done' | 'cancelled' | 'no_show';

/** Loan states are custody states, not money states. */
export type LoanState = 'out' | 'due' | 'overdue' | 'returned';

/**
 * A bookable service — the hairdresser, the podiatrist, the rented fridge.
 * `booked_today` is what stops a ward being offered a slot that no longer
 * exists.
 */
export interface CatalogItem {
  id: string;
  code: string;
  label: string;
  category: string;
  provider: string;
  duration_min: number;
  is_active: boolean;
  booked_today: number;
}

/** An appointment: somebody coming at a stated time. */
export interface ServiceBooking {
  id: string;
  item_id: string;
  item_label: string;
  item_code: string;
  category: string;
  stay_id: string | null;
  patient_id: string;
  patient_name: string;
  unit_id: string | null;
  unit_name: string | null;
  room_label: string | null;
  bed_label: string | null;
  scheduled_at: string;
  status: BookingStatus;
  note: string | null;
}

/**
 * A named provider (prestataire): the company or person who actually shows up.
 * Delivers one or more catalogue lines, and owns a weekly window with a hard
 * daily ceiling. A provider with no declared hours is not gated — the window
 * only binds once somebody writes it down.
 */
export interface ProviderService {
  id: string;
  code: string;
  label: string;
  category: string;
  duration_min: number;
}

/** One declared weekday window. `day_of_week` is 0 = Monday. */
export interface ProviderHour {
  id: string;
  day_of_week: number;
  starts: string;
  ends: string;
  max_appts: number;
}

export interface ProviderView {
  id: string;
  name: string;
  kind: 'internal' | 'external';
  contact: string | null;
  is_active: boolean;
  services: ProviderService[];
  hours: ProviderHour[];
}

/** One appointment inside a planning cell. */
export interface PlanningAppt {
  id: string;
  time: string;
  patient_name: string;
  unit_id: string | null;
  unit_name: string | null;
  item_label: string;
  status: BookingStatus;
}

/**
 * One provider-day of the grid.
 *
 * `booked` is the capacity truth and is never scope-filtered; `listed` is what
 * the viewer's périmètre exposes. They can differ, which is why the grid says
 * "hors périmètre" instead of showing a day emptier than it is.
 */
export interface PlanningDay {
  date: string;
  weekday: number;
  open: boolean;
  starts: string | null;
  ends: string | null;
  max: number | null;
  booked: number;
  listed: PlanningAppt[];
}

export interface PlanningProvider {
  id: string;
  name: string;
  kind: 'internal' | 'external';
  is_active: boolean;
  services: string[];
  days: PlanningDay[];
}

export interface PlanningResponse {
  from: string;
  days: number;
  timezone: string;
  providers: PlanningProvider[];
}

/** Why one day of a multi-day request did not become a booking. */
export interface SkippedDay {
  date: string;
  weekday: number;
  reason: 'closed' | 'outside_hours' | 'full' | 'duplicate' | 'not_present';
}

export interface BulkBookingResult {
  series_id: string;
  created: ServiceBooking[];
  skipped: SkippedDay[];
}

/**
 * Custody of a physical item. Distinct from a booking: nobody arrives at ten
 * o'clock with a fridge, and the question here is not "when" but "has it
 * come back".
 */
export interface ServiceLoan {
  id: string;
  asset_id: string;
  asset_label: string;
  asset_kind: string;
  stay_id: string | null;
  patient_id: string;
  patient_name: string;
  unit_id: string | null;
  unit_name: string | null;
  room_label: string | null;
  state: LoanState;
  lent_at: string;
  due_at: string | null;
  returned_at: string | null;
  lent_by: string | null;
  returned_by: string | null;
  note: string | null;
  /** Days past due, zero when on time. */
  days_overdue: number;
}

/** A single lendable unit inside a pool line. */
export interface LendableUnit {
  id: string;
  label: string;
}

/** A live (non-retired) pool device, with its status, for managing the pool. */
export interface PoolUnit {
  id: string;
  label: string;
  status: string;
}

/**
 * Rental pool, by kind: is there one left.
 *
 * `units` carries the lendable ones so the services desk can pick without a
 * Matériel grant — the pool belongs to services even though the register
 * behind it is shared.
 */
export interface PoolLine {
  kind: string;
  free: number;
  out: number;
  down: number;
  units: LendableUnit[];
  /** Every live (non-retired) unit of this kind, for managing the pool. */
  inventory: PoolUnit[];
}

// ---------------------------------------------------------------------------
// Visites
// ---------------------------------------------------------------------------

export type VisitStatus = 'expected' | 'present' | 'departed' | 'cancelled';

/**
 * A visit, logged against the **patient** rather than the bed. Visitors go to
 * the person, and a patient moved mid-afternoon should not leave four people
 * standing at an empty bed because the log recorded a location.
 */
export interface Visit {
  id: string;
  patient_id: string;
  patient_name: string;
  stay_id: string | null;
  unit_id: string | null;
  unit_name: string | null;
  room_label: string | null;
  visitor_name: string;
  visitor_relation: string | null;
  visitor_phone: string | null;
  badge_code: string | null;
  party_size: number;
  scheduled_at: string | null;
  arrived_at: string | null;
  departed_at: string | null;
  status: VisitStatus;
  recorded_by: string | null;
  note: string | null;
  /** How long this party has been inside, in minutes. Zero until they arrive. */
  minutes_present: number;
}

/**
 * Visiting hours for one unit on one weekday.
 *
 * `day_of_week` is Monday = 0, the convention the API exposes.
 */
export interface VisitingHours {
  id: string;
  unit_id: string;
  unit_name: string;
  day_of_week: number;
  starts: string;
  ends: string;
  max_visitors: number;
}

/** Whether a unit's doors are open right now, and how many are inside. */
export interface UnitOpen {
  unit_id: string;
  name: string;
  open: boolean;
  visitors_inside: number;
}

/** The lobby board's whole answer. */
export interface Lobby {
  present: Visit[];
  expected: Visit[];
  units: UnitOpen[];
  total_inside: number;
}

// ---------------------------------------------------------------------------
// Plan Blanc / surge
// ---------------------------------------------------------------------------

/**
 * A plan blanc is an event with a start, an owner and an end — not a view.
 * `beds_opened` against `beds_live` is what the lift has already undone.
 */
export interface PbActivation {
  id: string;
  status: 'active' | 'lifted';
  trigger_reason: string;
  triggered_by: string | null;
  triggered_by_name: string | null;
  /** Who commands the plan, as stated at the PC; empty shows the trigger. */
  commander_name: string | null;
  /** Beds the plan was opened for, stated at trigger time. */
  beds_requested: number | null;
  triggered_at: string;
  lifted_by: string | null;
  lifted_by_name: string | null;
  lifted_at: string | null;
  lift_reason: string | null;
  beds_opened: number;
  beds_live: number;
  recalls_total: number;
  recalls_acknowledged: number;
}

/** One room's surge potential, split by what it costs to use. */
export interface PbRoomSupply {
  room_id: string;
  room_label: string;
  unit_id: string;
  unit_name: string;
  capacity: number;
  bed_rows: number;
  /** Beds that fit without touching the room's stated capacity. */
  headroom: number;
  /** Beds that fit only by re-describing the room. */
  convertible: number;
  reactivatable: number;
  /** Existing beds currently switched off: bring one back ("transformer")
   * instead of standing up a new one ("ajouter"). */
  reactivables: { id: string; label: string }[];
}

export interface PbUnitSupply {
  unit_id: string;
  unit_name: string;
  active_beds: number;
  free_beds: number;
  headroom: number;
  convertible: number;
  reactivatable: number;
}

export interface PbSupply {
  units: PbUnitSupply[];
  rooms: PbRoomSupply[];
  total_headroom: number;
  total_convertible: number;
  total_reactivatable: number;
}

export interface PbOpenedBed {
  bed_id: string;
  label: string;
  room_label: string;
  unit_name: string;
  source: 'headroom' | 'open_space' | 'reactivated' | 'moved' | 'delestage';
}

export interface PbExpandedRoom {
  room_id: string;
  room_label: string;
  previous_capacity: number;
  raised_to: number;
}

/** What an open request actually did. Refusals are per item, not all-or-nothing. */
export interface PbOpenReport {
  opened: PbOpenedBed[];
  expanded: PbExpandedRoom[];
  reactivated: PbOpenedBed[];
  refused: string[];
}

/**
 * What the lift did, and — the part that matters — what it could not.
 * A `held` bed is one with a patient in it: reported, never forced.
 */
export interface PbLiftReport {
  activation_id: string;
  removed: number;
  retired: number;
  restored: number;
  left: number;
  held: number;
  held_detail: string[];
  capacity_restored: number;
  capacity_blocked: string[];
}

export interface PbUnitCapacity {
  unit_id: string;
  unit_name: string;
  target_free: number;
  target_take: number;
  surge_total: number;
  surge_free: number;
  surge_occupied: number;
  surge_unavailable: number;
  /** Opened by this activation, no longer a live bed. */
  surge_gone: number;
  unit_beds: number;
  unit_free: number;
}

export interface PbExpansion {
  room_id: string;
  room_label: string;
  previous_capacity: number;
  raised_to: number;
  current_capacity: number;
  restored: boolean;
}

export interface PbCapacity {
  activation_id: string;
  at: string;
  units: PbUnitCapacity[];
  total_surge: number;
  total_surge_free: number;
  total_unit_beds: number;
  total_unit_free: number;
  expansions: PbExpansion[];
}

/**
 * A surge bed as recorded. `bed_id` goes null once the bed is removed at
 * lift; `bed_label` stays, because the record has to outlive the bed.
 */
export interface PbOpenedBedRow {
  id: string;
  bed_id: string | null;
  bed_label: string;
  source: 'headroom' | 'open_space' | 'reactivated' | 'moved' | 'delestage';
  opened_at: string;
  closed_at: string | null;
  closed_as: 'removed' | 'retired' | 'restored' | 'left' | 'held' | null;
  unit_id: string | null;
  unit_name: string | null;
  room_label: string | null;
  is_active: boolean | null;
  state: string | null;
}

/**
 * A délestage undertaking. A promise, not a state: never reconciled
 * against actual discharges.
 */
export interface PbTarget {
  id: string;
  unit_id: string;
  unit_name: string;
  free_beds: number;
  take_beds: number;
  declared_by_name: string | null;
  declared_at: string;
  note: string | null;
}

export type PbRecallStatus = 'to_call' | 'called' | 'acknowledged' | 'unreachable' | 'declined';

/**
 * Nominative recall. A name, a free-text role, and when they say they can be
 * here. No contract, hours, rate, astreinte or replacement planning.
 */
export interface PbRecall {
  id: string;
  full_name: string;
  role_label: string;
  contact: string | null;
  status: PbRecallStatus;
  expected_at: string | null;
  acknowledged_at: string | null;
  note: string | null;
  called_by_name: string | null;
  created_at: string;
  updated_at: string;
}

export interface PbDelegation {
  id: string;
  from_name: string | null;
  to_name: string;
  scope: string;
  since: string;
  until_at: string | null;
  note: string | null;
}

export interface PbJournalEntry {
  id: string;
  entry_at: string;
  written_by_name: string | null;
  text: string;
}

// ---------------------------------------------------------------------------
// Plan Blanc — the victim chain
// ---------------------------------------------------------------------------

/**
 * One triage (relevé). The routing columns are a snapshot of the rule as it
 * stood when the victim was triaged, not a live join — the map can be retuned
 * mid-crisis and the record must still say what was true then.
 */
export interface PbTriageRecord {
  id: string;
  patient_id: string;
  patient_name: string;
  crisis_unit: string;
  severity: 'critical' | 'urgent' | 'standard' | 'minor';
  status: 'triaged' | 'activated' | 'not_taken' | 'cancelled';
  admission_kind: 'stationnaire' | 'ambulatoire' | 'none' | null;
  target_unit_label: string | null;
  approval_state: 'routed' | 'pending' | 'approved' | 'refused';
  recorded_at: string;
  note: string | null;
}

/** The result of placing a victim through the triage endpoint. */
export interface PbTriageResult {
  triage_id: string;
  status: string;
  admission_kind: string | null;
  approval_state: string;
  placed_unit_id: string | null;
  placed_unit_label: string | null;
  stay_id: string | null;
  consultation_id: string | null;
  supervision_request_id: string | null;
}

/** An off-rule placement awaiting the Supervision cell. */
export interface PbSupervisionRequest {
  id: string;
  patient_id: string;
  patient_name: string;
  kind: 'placement' | 'move';
  unit_label: string | null;
  reason: string;
  status: 'pending' | 'approved' | 'refused' | 'withdrawn';
  requested_by_name: string | null;
  requested_at: string;
  decided_by_name: string | null;
  decided_at: string | null;
}

/** A proposed real identity for a PB victim, pending the Recoupement cell. */
export interface PbCorrection {
  id: string;
  patient_id: string;
  pb_code: string | null;
  proposed_first_name: string;
  proposed_last_name: string;
  proposed_sex: string | null;
  proposed_birth_date: string | null;
  status: 'pending' | 'approved' | 'refused' | 'withdrawn';
  requested_by_name: string | null;
  requested_at: string;
  approved_by_name: string | null;
  approved_at: string | null;
}

/**
 * The return-to-normal checklist. Every figure is derived from the tables, so
 * `ready` cannot drift from reality the way a hand-ticked box can.
 */
export interface PbReconciliation {
  activation_id: string;
  pending_supervision: number;
  pending_corrections: number;
  active_crisis_stays: number;
  open_consultations: number;
  pb_victims_unreconciled: number;
  ready: boolean;
}

/**
 * What the triage screen needs to draw its pickers in one round trip: the
 * crisis units that actually have a destination rule (with the rule's default
 * target visible), and the printed PB bracelet pool.
 */
export interface PbVictimDirectory {
  crisis_units: {
    unit_id: string;
    code: string;
    name: string;
    admission_kind: 'stationnaire' | 'ambulatoire' | 'none';
    target_unit_id: string | null;
    target_unit_code: string | null;
    target_unit_name: string | null;
  }[];
  pb_pool: { patient_id: string; pb_code: string }[];
}

// ---------------------------------------------------------------------------
// The form engine (dynamic fiches)
// ---------------------------------------------------------------------------

/**
 * A form definition. The `schema` is the load-bearing part: sections of typed
 * fields plus an optional `scoring` block. The renderer reads this and draws
 * whatever form the data describes — nothing about a given fiche is hardcoded.
 */
export interface FormTemplate {
  id: string;
  code: string;
  version: number;
  industry: string | null;
  title: string;
  status: 'draft' | 'active' | 'retired';
  schema: FormSchema;
}

export interface FormSchema {
  sections?: FormSection[];
  scoring?: FormScoring;
}

export interface FormSection {
  key: string;
  label: string;
  fields: FormField[];
}

export interface FormField {
  key: string;
  label: string;
  type: 'text' | 'number' | 'choice' | 'boolean' | 'date';
  required?: boolean;
  /** Only for `choice`. Each option carries the value that gets summed if it is a scored field. */
  options?: { value: number | string; label: string }[];
}

export interface FormScoring {
  fields: string[];
  bands?: { min?: number; max?: number; label: string }[];
}

/** A submitted fiche. It carries its own schema snapshot, so it renders and
 * scores on its own even if the template is retired tomorrow. */
export interface FormResponse {
  id: string;
  template_code: string;
  template_version: number;
  patient_id: string | null;
  patient_name: string | null;
  activation_id: string | null;
  answers: Record<string, unknown>;
  score: number | null;
  score_band: string | null;
  filled_by_name: string | null;
  filled_at: string;
}

/**
 * One row of the export registry — what this caller may pull, and how much
 * of it there is.
 *
 * `count` is `null` when the server could not take it (a table too large to
 * count inside its budget). Shown as unknown rather than as zero: an empty
 * dataset and a broken one are different things to whoever is deciding
 * what to hand over.
 */
export interface ExportDataset {
  name: string;
  group: 'referentiel' | 'activite' | 'comptes' | 'plan_blanc';
  scoped: boolean;
  admin: boolean;
  importable: boolean;
  count: number | null;
  error?: string;
}

export interface ImportRowReport {
  line: number;
  ok: boolean;
  action?: string;
  id?: string;
  errors: string[];
}

/**
 * The result of an import attempt.
 *
 * `applied` is false both for a dry run and for a file that refused to
 * apply, so the UI must read `dry_run` and `rejected` to say which — the
 * two need different words in front of a person deciding whether to retry.
 */
export interface ImportReport {
  dataset: string;
  dry_run: boolean;
  applied: boolean;
  total: number;
  created: number;
  updated: number;
  rejected: number;
  rows: ImportRowReport[];
}
