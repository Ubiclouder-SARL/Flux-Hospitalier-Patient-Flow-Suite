/**
 * Thin typed wrapper over the backend HTTP API.
 *
 * The session is an `HttpOnly` cookie the browser holds: script cannot read it,
 * so a cross-site script cannot carry the credential off. This module only
 * carries the CSRF token, which the server demands echoed on state-changing
 * calls because the cookie is sent automatically and this is not. A refresh
 * still does not log anyone out — the cookie outlives the page — so the shared
 * ward terminal keeps its session without a readable token.
 */
import type {
  Asset,
  AvailabilityResponse,
  Bed,
  BlockReason,
  BlockRow,
  Bootstrap,
  Branding,
  Cockpit,
  CurrentUser,
  EffectivePolicy,
  Evaluation,
  ForecastResponse,
  SupplyResponse,
  HkChecklistItem,
  HkTurnover,
  HkUnitBoard,
  KitchenUnit,
  MaintenancePlan,
  MealMenu,
  MealOrder,
  MenuOption,
  PatientView,
  PlanningResponse,
  BulkBookingResult,
  ProviderView,
  Policy,
  PolicyView,
  PbActivation,
  PbCapacity,
  PbDelegation,
  PbJournalEntry,
  PbLiftReport,
  PbOpenReport,
  PbOpenedBedRow,
  PbRecall,
  PbSupply,
  PbTarget,
  PbTriageRecord,
  PbTriageResult,
  PbSupervisionRequest,
  PbCorrection,
  PbReconciliation,
  PbVictimDirectory,
  FormTemplate,
  FormResponse,
  PoolLine,
  PoolUnit,
  RoomType,
  ServiceBooking,
  ServiceLoan,
  StayView,
  NodeInput,
  StructureTree,
  UnitProfile,
  TransportBoard,
  TransportRequest,
  Visit,
  VisitingHours,
  Lobby,
  VehicleLoad,
  WorkOrder,
  WorkOrderPhoto,
  BedRequest,
  ProposeResult,
  RequestBreakdown,
  CatalogItem,
  ExportDataset,
  ImportReport,
} from './types';

/**
 * What this holds is the CSRF token — not the session.
 *
 * The session now lives in an `HttpOnly` cookie the browser owns and script
 * cannot read, which is the entire point: an XSS can no longer walk away with
 * the long-lived credential. What is left here is the value the server requires
 * echoed on every state-changing call, because the cookie is attached
 * automatically and this one is not.
 *
 * Keeping it somewhere script *can* read is deliberate. Without the cookie it
 * authenticates nothing, and the login response is the only place it is issued.
 */
import { apiPath, storageKey } from './tenant';

const CSRF_KEY = storageKey('pm.csrf');

export function getCsrf(): string | null {
  return localStorage.getItem(CSRF_KEY);
}

export function setCsrf(token: string | null) {
  if (token) localStorage.setItem(CSRF_KEY, token);
  else localStorage.removeItem(CSRF_KEY);
}

/**
 * Does this method change state?
 *
 * Mirrors the server's own rule. Reads need no CSRF token; anything that can
 * cause something does.
 */
function isStateChanging(method?: string): boolean {
  const m = (method ?? 'GET').toUpperCase();
  return m !== 'GET' && m !== 'HEAD' && m !== 'OPTIONS';
}

export class ApiError extends Error {
  constructor(
    public status: number,
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

// ---------------------------------------------------------------------------
// Demo/prospect funnel types
// ---------------------------------------------------------------------------

/** What the server currently allows the UI to show. */
export interface FunnelStatus {
  demo_requests: boolean;
  feedback: boolean;
  production: boolean;
  /** The hospital's registered name; on a hosted demo, the prospect's own. */
  hospital_name?: string | null;
}

/** The answer to a successful demo request. */
export interface DemoRequestResult {
  ok: boolean;
  slug: string;
  demo_url: string;
  email_sent: boolean;
  expires_at: string;
}

/** One registry row. Never carries the generated passwords. */
export interface Prospect {
  id: string;
  hospital_name: string;
  email: string;
  slug: string;
  locale: string;
  status: string;
  demo_expires_at: string | null;
  email_sent: boolean;
  email_error: string | null;
  notify_sent: boolean;
  notify_error: string | null;
  notes: string | null;
  created_at: string;
  updated_at: string;
}

/** One comment / improvement request from the login screen or the app. */
export interface FeedbackItem {
  id: string;
  category: string;
  message: string;
  hospital_name: string | null;
  email: string | null;
  source: string;
  tenant_slug: string | null;
  status: string;
  note: string | null;
  created_at: string;
  updated_at: string;
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  headers.set('accept', 'application/json');
  // FormData must not be given a content-type: the browser has to write the
  // multipart boundary itself, and overriding it makes the body unreadable
  // server-side. A caller that set a content-type deliberately keeps it —
  // the CSV import posts `text/csv` and would otherwise be labelled JSON.
  if (init.body && !(init.body instanceof FormData) && !headers.has('content-type')) {
    headers.set('content-type', 'application/json');
  }
  // The session rides on the httpOnly cookie, which the browser attaches to a
  // same-origin request by itself. The CSRF token is the one thing it cannot
  // attach, so that is what goes here — and only where it can matter.
  const csrf = getCsrf();
  if (csrf && isStateChanging(init.method)) {
    headers.set('x-csrf-token', csrf);
  }

  const res = await fetch(apiPath(path), { ...init, headers, credentials: 'same-origin' });

  if (res.status === 401) {
    setCsrf(null);
    throw new ApiError(401, 'unauthenticated', 'Your session has expired.');
  }

  const text = await res.text();
  const payload = text ? JSON.parse(text) : null;

  if (!res.ok) {
    // The server envelope is { code, message } (see crates/pm-server/src/
    // error.rs); reading any other key silently degrades every stable code
    // to 'error' and defeats localisation.
    const code = payload?.code ?? 'error';
    const message = payload?.message ?? res.statusText;
    throw new ApiError(res.status, code, message);
  }
  return payload as T;
}

/**
 * Build a `?a=b&c=d` string, dropping empty values.
 *
 * Module list endpoints all take a handful of optional filters; without one
 * helper every one of them grows its own slightly different version of this.
 * Booleans are stringified rather than dropped, because `?rentable=false` has
 * to reach the server to mean anything.
 */
function qs(params: Record<string, string | number | boolean | undefined | null>): string {
  const entries = Object.entries(params)
    .filter(([, v]) => v !== undefined && v !== null && v !== '')
    .map(([k, v]) => [k, String(v)] as [string, string]);
  return entries.length ? `?${new URLSearchParams(entries).toString()}` : '';
}

export const api = {
  login: (username: string, password: string) =>
    request<{ token: string; csrf_token: string; user: CurrentUser }>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    }),
  logout: () => request<void>('/api/auth/logout', { method: 'POST' }),
  me: () => request<CurrentUser>('/api/auth/me'),

  /**
   * Mint a single-use ticket for the `/ws` handshake.
   *
   * A browser cannot send an `Authorization` header when it opens a WebSocket,
   * so the socket authenticates with this instead of the session token. The
   * token must not go in the URL: proxies log full request lines and the browser
   * keeps history, and the token lives for hours. A ticket lives for seconds and
   * can be spent once.
   */
  wsTicket: () =>
    request<{ ticket: string; expires_in: number }>('/api/auth/ws-ticket', { method: 'POST' }),

  bootstrap: () => request<Bootstrap>('/api/bootstrap'),
  /** Public: the login screen needs the hospital's colours before it has a token. */
  branding: () => request<Branding>('/api/branding'),
  demoAccounts: () => request<{ demo_accounts_enabled: boolean }>('/api/demo-accounts'),
  cockpit: (at?: string) =>
    request<Cockpit>(`/api/cockpit${at ? `?at=${encodeURIComponent(at)}` : ''}`),
  planning: (from: string, days: number) =>
    request<PlanningResponse>(`/api/planning?from=${encodeURIComponent(from)}&days=${days}`),
  availability: (params: Record<string, string | undefined> = {}) => {
    const qs = new URLSearchParams(
      Object.entries(params).filter(([, v]) => v !== undefined && v !== '') as [string, string][],
    ).toString();
    return request<AvailabilityResponse>(`/api/availability${qs ? `?${qs}` : ''}`);
  },
  forecast: (params: { days?: number; at?: number; unit_id?: string; units?: string } = {}) =>
    request<ForecastResponse>(`/api/forecast${qs(params)}`),
  /**
   * The offer, listed rather than counted.
   *
   * `until` switches the question from "free at this instant" to "free for the
   * whole interval". Without it a bed free at 14:00 but taken the next morning
   * reads as an offer for a three-day request, which is exactly the mistake
   * the field exists to prevent.
   */
  forecastSupply: (
    params: {
      date?: string;
      at?: number;
      until?: string;
      unit_id?: string;
      units?: string;
      attrs?: string;
    } = {},
  ) => request<SupplyResponse>(`/api/forecast/supply${qs(params)}`),

  // The patient directory is unit-scoped: an empty query lists the patients the
  // caller's own units have cared for (admins and unscoped roles see everyone).
  // A real search term is a cross-unit lookup — the admission picker must find
  // someone who is not yet on your ward's books — and the server treats it as
  // such: it requires the term and audits every call. So an empty box browses,
  // a typed name searches. Every picker here types a name (they gate on >= 2
  // chars), so admission keeps working for any patient while the silent,
  // unbounded registry dump is gone.
  patients: (q: string = '') => {
    const term = q.trim();
    return term
      ? request<PatientView[]>(`/api/patients/search?q=${encodeURIComponent(term)}`)
      : request<PatientView[]>('/api/patients');
  },
  patient: (id: string) => request<PatientView>(`/api/patients/${id}`),
  createPatient: (body: Record<string, unknown>) =>
    request<PatientView>('/api/patients', { method: 'POST', body: JSON.stringify(body) }),
  // A field left out of `body` keeps what is stored; sending it as `null`
  // clears it. The two are different verbs on the server and the caller has
  // to keep them apart — see `clearable` in the API.
  updatePatient: (id: string, body: Record<string, unknown>) =>
    request<PatientView>(`/api/patients/${id}`, { method: 'PUT', body: JSON.stringify(body) }),
  deletePatient: (id: string) =>
    request<{ ok: boolean }>(`/api/patients/${id}`, { method: 'DELETE' }),
  setPatientTags: (id: string, tags: string[]) =>
    request<{ ok: boolean }>(`/api/patients/${id}/tags`, {
      method: 'POST',
      body: JSON.stringify({ tags }),
    }),

  stays: (status?: string) =>
    request<StayView[]>(`/api/stays${status ? `?status=${status}` : ''}`),
  evaluate: (body: Record<string, unknown>) =>
    request<Evaluation>('/api/stays/evaluate', { method: 'POST', body: JSON.stringify(body) }),
  admit: (body: Record<string, unknown>) =>
    request<StayView>('/api/stays/admit', { method: 'POST', body: JSON.stringify(body) }),
  activate: (id: string, body: Record<string, unknown> = {}) =>
    request<StayView>(`/api/stays/${id}/activate`, { method: 'POST', body: JSON.stringify(body) }),
  discharge: (id: string, body: Record<string, unknown> = {}) =>
    request<StayView>(`/api/stays/${id}/discharge`, { method: 'POST', body: JSON.stringify(body) }),
  move: (id: string, body: Record<string, unknown>) =>
    request<StayView>(`/api/stays/${id}/move`, { method: 'POST', body: JSON.stringify(body) }),

  requests: () => request<BedRequest[]>('/api/requests'),
  createRequest: (body: Record<string, unknown>) =>
    request<BedRequest>('/api/requests', { method: 'POST', body: JSON.stringify(body) }),
  proposeRequest: (id: string, body: Record<string, unknown>) =>
    request<ProposeResult>(`/api/requests/${id}/propose`, {
      method: 'POST',
      body: JSON.stringify(body),
    }),
  requestBreakdown: (id: string) =>
    request<RequestBreakdown>(`/api/requests/${id}/breakdown`),
  acceptRequest: (id: string, proposalId: string) =>
    request<BedRequest>(`/api/requests/${id}/accept`, {
      method: 'POST',
      body: JSON.stringify({ proposal_id: proposalId }),
    }),
  declineRequest: (id: string, reason: string) =>
    request<BedRequest>(`/api/requests/${id}/decline`, {
      method: 'POST',
      body: JSON.stringify({ reason }),
    }),
  escalateRequest: (id: string, reason: string) =>
    request<BedRequest>(`/api/requests/${id}/escalate`, {
      method: 'POST',
      body: JSON.stringify({ reason }),
    }),

  hygiene: {
    turnovers: (params: { state?: string; unit?: string; units?: string; limit?: number } = {}) =>
      request<HkTurnover[]>(`/api/hygiene/turnovers${qs(params)}`),
    create: (body: {
      room_id: string;
      bed_id?: string | null;
      kind?: string;
      departed_stay_id?: string | null;
      note?: string | null;
    }) => request<HkTurnover>('/api/hygiene/turnovers', { method: 'POST', body: JSON.stringify(body) }),
    start: (id: string) => request<HkTurnover>(`/api/hygiene/turnovers/${id}/start`, { method: 'POST' }),
    check: (id: string, item_code: string, checked: boolean) =>
      request<{ ok: boolean }>(`/api/hygiene/turnovers/${id}/check`, {
        method: 'POST',
        body: JSON.stringify({ item_code, checked }),
      }),
    cleaned: (id: string) =>
      request<{ ok: boolean }>(`/api/hygiene/turnovers/${id}/cleaned`, { method: 'POST' }),
    inspect: (id: string, passed: boolean, note?: string | null) =>
      request<{ ok: boolean }>(`/api/hygiene/turnovers/${id}/inspect`, {
        method: 'POST',
        body: JSON.stringify({ passed, note }),
      }),
    abort: (id: string, note?: string | null) =>
      request<{ ok: boolean }>(`/api/hygiene/turnovers/${id}/abort`, {
        method: 'POST',
        body: JSON.stringify({ note }),
      }),
    checklist: (kind = 'standard') =>
      request<HkChecklistItem[]>(`/api/hygiene/checklist?kind=${encodeURIComponent(kind)}`),
    board: () => request<HkUnitBoard[]>('/api/hygiene/board'),
  },

  materiel: {
    assets: (params: { kind?: string; status?: string; q?: string; rentable?: boolean; limit?: number } = {}) =>
      request<Asset[]>(`/api/materiel/assets${qs(params)}`),
    asset: (id: string) => request<Asset>(`/api/materiel/assets/${id}`),
    createAsset: (body: {
      kind: string;
      label: string;
      serial?: string | null;
      vendor?: string | null;
      model?: string | null;
      purchase_date?: string | null;
      bed_id?: string | null;
      unit_id?: string | null;
      room_id?: string | null;
      rentable?: boolean;
      notes?: string | null;
    }) => request<Asset>('/api/materiel/assets', { method: 'POST', body: JSON.stringify(body) }),
    updateAsset: (id: string, body: Record<string, unknown>) =>
      request<Asset>(`/api/materiel/assets/${id}`, { method: 'PATCH', body: JSON.stringify(body) }),
    forBed: (bedId: string) => request<Asset[]>(`/api/materiel/assets/for-bed/${bedId}`),

    workorders: (params: { status?: string; priority?: string; unit?: string; units?: string; mine?: boolean; limit?: number } = {}) =>
      request<WorkOrder[]>(`/api/materiel/workorders${qs(params)}`),
    createWorkorder: (body: {
      title: string;
      detail?: string | null;
      kind?: string;
      priority?: string;
      asset_id?: string | null;
      room_id?: string | null;
      bed_id?: string | null;
      target_label?: string | null;
      due_at?: string | null;
      assigned_to?: string | null;
    }) => request<WorkOrder>('/api/materiel/workorders', { method: 'POST', body: JSON.stringify(body) }),
    photos: (orderId: string) =>
      request<WorkOrderPhoto[]>(`/api/materiel/workorders/${orderId}/photos`),
    /**
     * Upload photos for an order.
     *
     * Multipart rather than base64 in JSON: four phone photos is ~20 MB, and
     * base64 would make that 27 MB of text for the server to decode before it
     * could even look at it.
     */
    uploadPhotos: (orderId: string, files: File[]) => {
      const form = new FormData();
      files.forEach((f) => form.append('photos', f));
      return request<WorkOrderPhoto[]>(`/api/materiel/workorders/${orderId}/photos`, {
        method: 'POST',
        body: form,
      });
    },
    /**
     * Fetch a stored photo as an object URL.
     *
     * The session rides on the httpOnly cookie, so no header has to be
     * hand-built here any more — the browser attaches the credential to the
     * same-origin request itself. The caller owns the URL and must revoke it
     * when the view goes away.
     */
    photoBlobUrl: async (storedName: string): Promise<string> => {
      const res = await fetch(apiPath(`/api/materiel/photos/${encodeURIComponent(storedName)}`), {
        credentials: 'same-origin',
      });
      if (!res.ok) throw new ApiError(res.status, 'photo_error', `HTTP ${res.status}`);
      return URL.createObjectURL(await res.blob());
    },
    setWorkorderStatus: (id: string, status: string, note?: string | null) =>
      request<{ ok: boolean; previous: string; released_bed: string | null; status: string }>(
        `/api/materiel/workorders/${id}/status`,
        { method: 'POST', body: JSON.stringify({ status, note }) },
      ),
    assignWorkorder: (id: string, assigned_to: string | null) =>
      request<{ ok: boolean }>(`/api/materiel/workorders/${id}/assign`, {
        method: 'POST',
        body: JSON.stringify({ assigned_to }),
      }),

    plans: () => request<MaintenancePlan[]>('/api/materiel/plans'),
    createPlan: (body: {
      title: string;
      asset_kind: string;
      asset_id?: string | null;
      interval_days: number;
      assign_role?: string | null;
      first_due_at?: string | null;
    }) => request<{ ok: boolean }>('/api/materiel/plans', { method: 'POST', body: JSON.stringify(body) }),
    runPlan: (id: string) =>
      request<{ ok: boolean; created: number }>(`/api/materiel/plans/${id}/run`, { method: 'POST' }),
    togglePlan: (id: string) =>
      request<{ ok: boolean; is_active: boolean }>(`/api/materiel/plans/${id}/toggle`, { method: 'POST' }),
  },

  repas: {
    menus: (
      params: { date?: string; unit?: string; meal?: string; include_retired?: boolean } = {},
    ) => request<MealMenu[]>(`/api/repas/menus${qs(params)}`),
    createMenu: (body: {
      date: string;
      meal: string;
      unit_id: string;
      title: string;
      options?: MenuOption[];
    }) => request<MealMenu>('/api/repas/menus', { method: 'POST', body: JSON.stringify(body) }),
    /**
     * Retire a menu, or bring it back.
     *
     * Retiring rather than deleting: orders point at the menu, and a tray that
     * was cooked and served is a fact. The retired menu drops out of the ward
     * screens but keeps its history.
     */
    toggleMenu: (id: string) =>
      request<{ id: string; is_active: boolean }>(`/api/repas/menus/${id}/toggle`, {
        method: 'POST',
      }),

    orders: (params: { date?: string; meal?: string; unit?: string; status?: string } = {}) =>
      request<MealOrder[]>(`/api/repas/orders${qs(params)}`),
    /**
     * Placing an order is an upsert: re-posting the same (stay, date, meal)
     * updates the existing slot rather than erroring, because a ward changing a
     * regime changes it in place rather than deleting and recreating.
     */
    order: (body: {
      stay_id: string;
      date: string;
      meal: string;
      menu_id?: string | null;
      option_code?: string | null;
      note?: string | null;
    }) => request<MealOrder>('/api/repas/orders', { method: 'POST', body: JSON.stringify(body) }),
    /**
     * Bulk place/update/cancel the same option for many patients at once.
     * `action` is "set" (default) or "cancel". Stays outside the caller's
     * units are skipped; stays whose own ward does not serve the chosen regime
     * are *rejected* and the reasons come back de-duplicated. Both counts are
     * reported so the screen can tell "not yours" apart from "not on the menu".
     */
    ordersBulk: (body: {
      stay_ids: string[];
      date: string;
      meal: string;
      action?: 'set' | 'cancel';
      option_code?: string | null;
    }) =>
      request<{
        done: number;
        skipped: number;
        rejected: number;
        rejected_reasons: string[];
      }>('/api/repas/orders/bulk', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    setOrderStatus: (id: string, status: string) =>
      request<{ ok: boolean }>(`/api/repas/orders/${id}/status`, {
        method: 'POST',
        body: JSON.stringify({ status }),
      }),

    kitchen: (params: { date?: string; meal?: string; unit?: string } = {}) =>
      request<KitchenUnit[]>(`/api/repas/kitchen${qs(params)}`),
  },

  /**
   * Plan Blanc — the surge plan.
   *
   * Every route below the activation carries its id, so nothing here can act
   * on "the current surge" by accident: you have to say which one. Reads are
   * open to anyone the module is granted to; the writes that change capacity
   * need the `crisis_manager` role and come back 403 with the caller's own
   * role named if they do not have it.
   */
  planblanc: {
    /** The running activation, or null when there is none. */
    current: () => request<PbActivation | null>('/api/plan-blanc/current'),

    /**
     * Recent activations, newest first. Without this the capacity, recall
     * and journal screens go blank the moment the crisis is lifted, which
     * is exactly when somebody wants to read them.
     */
    activations: (limit?: number) =>
      request<PbActivation[]>(`/api/plan-blanc/activations${qs({ limit })}`),

    /** Where surge beds could come from, before deciding to open any. */
    supply: (params: { unit?: string } = {}) =>
      request<PbSupply>(`/api/plan-blanc/supply${qs(params)}`),

    /** Trigger the plan, optionally standing beds up in the same breath. */
    activate: (body: {
      reason: string;
      beds_requested?: number;
      commander_name?: string;
      triggered_at?: string;
      open?: {
        rooms?: { room_id: string; beds: number; convert?: boolean }[];
        reactivate?: string[];
      };
    }) =>
      request<{ activation: PbActivation; report: PbOpenReport }>('/api/plan-blanc/activate', {
        method: 'POST',
        body: JSON.stringify(body),
      }),

    /** End it, undoing exactly what this activation did. */
    lift: (id: string, reason: string) =>
      request<PbLiftReport>(`/api/plan-blanc/${id}/lift`, {
        method: 'POST',
        body: JSON.stringify({ reason }),
      }),

    /** Correct the public facts of a running plan (reason, beds, commander, hour). */
    update: (
      id: string,
      body: {
        trigger_reason?: string;
        commander_name?: string;
        beds_requested?: number;
        triggered_at?: string;
      },
    ) =>
      request<PbActivation>(`/api/plan-blanc/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),

    capacity: (id: string) => request<PbCapacity>(`/api/plan-blanc/${id}/capacity`),
    beds: (id: string) => request<PbOpenedBedRow[]>(`/api/plan-blanc/${id}/beds`),
    openBeds: (
      id: string,
      body: {
        rooms?: { room_id: string; beds: number; convert?: boolean }[];
        reactivate?: string[];
      },
    ) =>
      request<PbOpenReport>(`/api/plan-blanc/${id}/beds`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    closeBed: (id: string, bedId: string) =>
      request<{ ok: boolean; closed_as: string }>(`/api/plan-blanc/${id}/beds/${bedId}/close`, {
        method: 'POST',
      }),

    targets: (id: string) => request<PbTarget[]>(`/api/plan-blanc/${id}/targets`),
    setTarget: (
      id: string,
      body: { unit_id: string; free_beds: number; take_beds: number; note?: string | null },
    ) => request<PbTarget>(`/api/plan-blanc/${id}/targets`, {
      method: 'POST',
      body: JSON.stringify(body),
    }),

    recalls: (id: string) => request<PbRecall[]>(`/api/plan-blanc/${id}/recalls`),
    addRecall: (
      id: string,
      body: {
        full_name: string;
        role_label?: string;
        contact?: string | null;
        note?: string | null;
      },
    ) =>
      request<PbRecall>(`/api/plan-blanc/${id}/recalls`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    patchRecall: (
      id: string,
      recallId: string,
      body: {
        full_name?: string;
        role_label?: string | null;
        contact?: string | null;
        status?: string;
        expected_at?: string | null;
        note?: string | null;
      },
    ) =>
      request<PbRecall>(`/api/plan-blanc/${id}/recalls/${recallId}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),

    delegations: (id: string) => request<PbDelegation[]>(`/api/plan-blanc/${id}/delegations`),
    addDelegation: (
      id: string,
      body: {
        to_name: string;
        scope: string;
        until_at?: string | null;
        to_user?: string | null;
        note?: string | null;
      },
    ) =>
      request<PbDelegation>(`/api/plan-blanc/${id}/delegations`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),

    journal: (id: string, limit?: number) =>
      request<PbJournalEntry[]>(`/api/plan-blanc/${id}/journal${qs({ limit })}`),
    addJournal: (id: string, text: string) =>
      request<PbJournalEntry>(`/api/plan-blanc/${id}/journal`, {
        method: 'POST',
        body: JSON.stringify({ text }),
      }),

    // --- The victim chain -------------------------------------------------
    // Triage is open to any module member: the nurse who finds the victim is
    // not a crisis manager. The two approval gates are role-gated on the
    // server (supervision_approver / recoupement_officer) with a four-eyes
    // rule, so the UI shows the buttons and lets the server refuse the wrong
    // hands rather than trying to predict them here.
    victimDirectory: () => request<PbVictimDirectory>('/api/plan-blanc/victim-directory'),
    triage: (id: string) => request<PbTriageRecord[]>(`/api/plan-blanc/${id}/triage`),
    postTriage: (
      id: string,
      body: {
        patient_id: string;
        crisis_unit_id: string;
        severity: string;
        note?: string | null;
        override_unit_id?: string | null;
        bed_id?: string | null;
      },
    ) =>
      request<PbTriageResult>(`/api/plan-blanc/${id}/triage`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),

    supervision: (id: string) =>
      request<PbSupervisionRequest[]>(`/api/plan-blanc/${id}/supervision`),
    approveSupervision: (id: string, rid: string, note?: string | null) =>
      request<{ status: string }>(`/api/plan-blanc/${id}/supervision/${rid}/approve`, {
        method: 'POST',
        body: JSON.stringify({ note }),
      }),
    refuseSupervision: (id: string, rid: string, note?: string | null) =>
      request<{ status: string }>(`/api/plan-blanc/${id}/supervision/${rid}/refuse`, {
        method: 'POST',
        body: JSON.stringify({ note }),
      }),

    corrections: (id: string) => request<PbCorrection[]>(`/api/plan-blanc/${id}/corrections`),
    proposeCorrection: (
      id: string,
      body: {
        patient_id: string;
        first_name: string;
        last_name: string;
        sex?: string | null;
        birth_date?: string | null;
        note?: string | null;
      },
    ) =>
      request<{ correction_id: string; status: string }>(`/api/plan-blanc/${id}/corrections`, {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    approveCorrection: (id: string, cid: string, note?: string | null) =>
      request<{ status: string; patient_id: string }>(
        `/api/plan-blanc/${id}/corrections/${cid}/approve`,
        { method: 'POST', body: JSON.stringify({ note }) },
      ),
    refuseCorrection: (id: string, cid: string, note?: string | null) =>
      request<{ status: string }>(`/api/plan-blanc/${id}/corrections/${cid}/refuse`, {
        method: 'POST',
        body: JSON.stringify({ note }),
      }),

    reconciliation: (id: string) =>
      request<PbReconciliation>(`/api/plan-blanc/${id}/reconciliation`),
  },

  /**
   * The form engine. Not module-gated the way the surge is: a fiche is a
   * clinical record, not a crisis-only artefact, so any signed-in user can
   * read active templates and fill one. Authoring (create/activate) is
   * admin-only, and activation is frozen while a plan blanc runs.
   */
  forms: {
    templates: (params: { industry?: string; code?: string; status?: string } = {}) =>
      request<FormTemplate[]>(`/api/forms/templates${qs(params)}`),
    template: (id: string) => request<FormTemplate>(`/api/forms/templates/${id}`),
    createTemplate: (body: {
      code: string;
      industry?: string | null;
      title: string;
      schema: unknown;
    }) =>
      request<FormTemplate>('/api/forms/templates', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    activateTemplate: (id: string) =>
      request<FormTemplate>(`/api/forms/templates/${id}/activate`, { method: 'POST' }),
    responses: (params: { patient_id?: string; activation_id?: string } = {}) =>
      request<FormResponse[]>(`/api/forms/responses${qs(params)}`),
    submitResponse: (body: {
      template_id: string;
      patient_id?: string | null;
      stay_id?: string | null;
      activation_id?: string | null;
      answers: Record<string, unknown>;
    }) =>
      request<{ response_id: string; score: number | null; score_band: string | null }>(
        '/api/forms/responses',
        { method: 'POST', body: JSON.stringify(body) },
      ),
  },

  transports: {
    requests: (
      params: { status?: string; unit?: string; from?: string; to?: string; mine?: boolean; limit?: number } = {},
    ) => request<TransportRequest[]>(`/api/transports/requests${qs(params)}`),
    createRequest: (body: {
      patient_id: string;
      stay_id?: string | null;
      kind?: string;
      reason?: string | null;
      scheduled_at: string;
      from_unit_id?: string | null;
      to_unit_id?: string | null;
      destination?: string | null;
      /**
       * What the crew should prepare for. Omit to take the patient's current
       * level; pass it to record that this trip differs.
       */
      mobility_level?: string | null;
      /**
       * Only honoured upward: setting it true raises the level to at least
       * wheelchair. The server derives the flag from the level, so the two
       * cannot disagree on the stored row.
       */
      needs_wheelchair?: boolean;
      companion_seats?: number | null;
    }) => request<TransportRequest>('/api/transports/requests', {
      method: 'POST',
      body: JSON.stringify(body),
    }),
    setRequestStatus: (id: string, status: string, note?: string | null) =>
      request<{ ok: boolean; previous: string; status: string }>(
        `/api/transports/requests/${id}/status`,
        { method: 'POST', body: JSON.stringify({ status, note }) },
      ),
    /**
     * Assigning is what promotes a bare request to a scheduled run. The server
     * refuses when the vehicle is already full for that window, so the caller
     * must surface the reason rather than assume the button worked.
     */
    assign: (id: string, vehicle_id: string | null, crew_user_id?: string | null) =>
      request<{ ok: boolean }>(`/api/transports/requests/${id}/assign`, {
        method: 'POST',
        body: JSON.stringify({ vehicle_id, crew_user_id }),
      }),
    vehicles: () => request<VehicleLoad[]>('/api/transports/vehicles'),
    createVehicle: (body: { label: string; kind?: string; seats?: number }) =>
      request<VehicleLoad>('/api/transports/vehicles', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    /**
     * Take a vehicle out of the fleet, or put it back.
     *
     * Refused with a 409 while the vehicle still carries scheduled runs — the
     * caller has to move that work first, so surface the server's message
     * rather than swallowing it into a generic failure.
     */
    toggleVehicle: (id: string) =>
      request<{ id: string; is_active: boolean }>(`/api/transports/vehicles/${id}/toggle`, {
        method: 'POST',
      }),
    board: () => request<TransportBoard>('/api/transports/board'),
  },

  services: {
    catalog: (params: { category?: string; active?: boolean } = {}) =>
      request<CatalogItem[]>(`/api/services/catalog${qs(params)}`),
    createItem: (body: {
      code: string;
      label: string;
      category: string;
      provider?: string;
      duration_min?: number;
      rentable?: boolean;
    }) =>
      request<CatalogItem>('/api/services/catalog', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    bookings: (
      params: { from?: string; to?: string; unit?: string; status?: string; category?: string } = {},
    ) => request<ServiceBooking[]>(`/api/services/bookings${qs(params)}`),
    createBooking: (body: {
      item_id: string;
      patient_id: string;
      stay_id?: string | null;
      scheduled_at: string;
      unit_id?: string | null;
      room_id?: string | null;
      bed_id?: string | null;
      note?: string | null;
    }) =>
      request<ServiceBooking>('/api/services/bookings', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    setBookingStatus: (id: string, status: string) =>
      request<{ ok: boolean }>(`/api/services/bookings/${id}/status`, {
        method: 'POST',
        body: JSON.stringify({ status }),
      }),
    /**
     * Books one service across a range of hospital days in a single decision.
     * Days the provider is closed, that are already full, that fall outside the
     * declared window, or that the patient does not spend in hospital are not
     * errors — they come back in `skipped` with a reason, so the desk can see
     * what the week actually looks like rather than being told "no".
     */
    bookingsBulk: (body: {
      item_id: string;
      patient_id: string;
      stay_id?: string | null;
      unit_id?: string | null;
      from: string;
      to?: string | null;
      time: string;
      weekdays?: number[] | null;
      note?: string | null;
    }) =>
      request<BulkBookingResult>('/api/services/bookings/bulk', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    /** Undo a whole multi-day series at once. Cancels only what the caller may see. */
    cancelSeries: (seriesId: string) =>
      request<{ ok: boolean; cancelled: number }>(
        `/api/services/bookings/series/${seriesId}/cancel`,
        { method: 'POST' },
      ),
    providers: () => request<ProviderView[]>('/api/services/providers'),
    /** Upsert by name: the same name twice updates rather than duplicates. */
    upsertProvider: (body: {
      name: string;
      kind?: 'internal' | 'external';
      contact?: string | null;
      is_active?: boolean;
      service_codes?: string[] | null;
    }) =>
      request<ProviderView>('/api/services/providers', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    deleteProvider: (id: string) =>
      request<{ ok: boolean }>(`/api/services/providers/${id}`, { method: 'DELETE' }),
    setProviderHours: (
      id: string,
      body: { day_of_week: number; starts: string; ends: string; max_appts: number },
    ) =>
      request<{ id: string; day_of_week: number; starts: string; ends: string; max_appts: number }>(
        `/api/services/providers/${id}/hours`,
        { method: 'POST', body: JSON.stringify(body) },
      ),
    clearProviderHours: (id: string, dayOfWeek: number) =>
      request<{ ok: boolean }>(`/api/services/providers/${id}/hours/${dayOfWeek}`, {
        method: 'DELETE',
      }),
    planning: (params: { from?: string; days?: number; unit?: string } = {}) =>
      request<PlanningResponse>(`/api/services/planning${qs(params)}`),
    loans: (params: { state?: string; unit?: string; stay?: string } = {}) =>
      request<ServiceLoan[]>(`/api/services/loans${qs(params)}`),
    /**
     * Lending is the one action that can be wrong in a way a booking cannot:
     * if two patients are told they each have a TV, the register is worthless.
     * The server refuses a second loan of the same unit, so surface the reason.
     */
    lend: (body: {
      asset_id: string;
      patient_id: string;
      stay_id?: string | null;
      room_id?: string | null;
      unit_id?: string | null;
      due_at?: string | null;
      note?: string | null;
    }) => request<ServiceLoan>('/api/services/loans', { method: 'POST', body: JSON.stringify(body) }),
    returnLoan: (id: string, note?: string | null) =>
      request<{ ok: boolean }>(`/api/services/loans/${id}/return`, {
        method: 'POST',
        body: JSON.stringify({ note }),
      }),
    /**
     * The discharge screen's question: what is this patient still holding.
     * This is the single most valuable list in the module.
     */
    pendingDischarge: () => request<ServiceLoan[]>('/api/services/loans/pending-discharge'),
    pool: () => request<PoolLine[]>('/api/services/pool'),
    /**
     * The pool is managed here, not in the equipment register: the desk adds
     * the new fridge and retires the broken one with the services grant.
     * The number is the physical label, typed as written on the sticker,
     * unique per device type — a duplicate comes back as a 409.
     */
    poolAdd: (body: { kind: string; label: string; notes?: string | null }) =>
      request<PoolUnit>('/api/services/pool', { method: 'POST', body: JSON.stringify(body) }),
    poolUpdate: (id: string, body: { kind?: string; label?: string; notes?: string | null }) =>
      request<PoolUnit>(`/api/services/pool/${id}`, {
        method: 'PATCH',
        body: JSON.stringify(body),
      }),
    poolRetire: (id: string) =>
      request<{ ok: boolean }>(`/api/services/pool/${id}/retire`, { method: 'POST' }),
  },

  visites: {
    visits: (
      params: { status?: string; unit?: string; patient?: string; from?: string; to?: string } = {},
    ) => request<Visit[]>(`/api/visites/visits${qs(params)}`),
    createVisit: (body: {
      patient_id: string;
      stay_id?: string | null;
      visitor_name: string;
      visitor_relation?: string | null;
      visitor_phone?: string | null;
      party_size?: number;
      scheduled_at?: string | null;
      unit_id?: string | null;
      note?: string | null;
    }) => request<Visit>('/api/visites/visits', { method: 'POST', body: JSON.stringify(body) }),
    /**
     * Arriving is refused while the unit's visiting hours are closed, unless
     * `override_hours` is set. The rule is a default, not a wall — a dying
     * patient's family does not wait for 14:00 — but the desk has to say so
     * out loud, and the override has to be a deliberate click rather than an
     * accident.
     */
    arrive: (id: string, overrideHours = false) =>
      request<{ ok: boolean; badge_code: string; party_size: number }>(
        `/api/visites/visits/${id}/arrive`,
        { method: 'POST', body: JSON.stringify({ override_hours: overrideHours }) },
      ),
    depart: (id: string) =>
      request<{ ok: boolean }>(`/api/visites/visits/${id}/depart`, { method: 'POST' }),
    cancel: (id: string) =>
      request<{ ok: boolean }>(`/api/visites/visits/${id}/cancel`, { method: 'POST' }),
    hours: () => request<VisitingHours[]>('/api/visites/hours'),
    setHours: (body: {
      unit_id: string;
      day_of_week: number;
      starts: string;
      ends: string;
      max_visitors?: number;
    }) => request<VisitingHours>('/api/visites/hours', { method: 'POST', body: JSON.stringify(body) }),
    deleteHours: (id: string) =>
      request<{ ok: boolean }>(`/api/visites/hours/${id}`, { method: 'DELETE' }),
    lobby: () => request<Lobby>('/api/visites/lobby'),
  },

  /**
   * Bed blocks, from the ward's side.
   *
   * Placing and lifting a block is an operational act, not an administrative
   * one: the person who sees the flooded floor is the person who should be able
   * to take the bed out of circulation, and the person who fixed it should be
   * able to put it back without waiting for someone with a different job title.
   */
  blocks: {
    list: (params: { state?: 'active' | 'upcoming' | 'all'; units?: string[] } = {}) => {
      const q = new URLSearchParams();
      if (params.state) q.set('state', params.state);
      if (params.units?.length) q.set('units', params.units.join(','));
      const qs = q.toString();
      return request<BlockRow[]>(`/api/blocks${qs ? `?${qs}` : ''}`);
    },
    /**
     * What may be picked right now. The registry itself is an admin screen;
     * a coordinator placing a block only needs the live entries, with the
     * label already resolved, and has no business seeing the usage counts or
     * the retired ones.
     */
    reasons: () =>
      request<{ id: string; code: string; color: string; label: string }[]>('/api/block-reasons'),
    create: (body: {
      bed_id: string;
      kind: string;
      reason_code?: string | null;
      reason?: string | null;
      starts_at: string;
      ends_at?: string | null;
    }) => request<{ ok: boolean; id: string }>('/api/blocks', { method: 'POST', body: JSON.stringify(body) }),
    lift: (id: string) =>
      request<{ ok: boolean }>(`/api/blocks/${id}/lift`, { method: 'POST' }),
  },

  admin: {
    /**
     * The hospital's own shape: hôpital → bâtiment → pôle → unité, plus the
     * specialty list. Each node carries what hangs off it, so the UI can say
     * what blocks a deletion in the viewer's own language instead of
     * reading a sentence the server wrote.
     */
    structure: () => request<StructureTree>('/api/admin/structure'),
    unitProfiles: () => request<UnitProfile[]>('/api/admin/unit-profiles'),
    createUnitProfile: (body: Record<string, unknown>) =>
      request<{ ok: boolean; id: string; code: string }>('/api/admin/unit-profiles', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateUnitProfile: (code: string, body: Record<string, unknown>) =>
      request<{ ok: boolean; code: string }>(`/api/admin/unit-profiles/${code}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteUnitProfile: (code: string) =>
      request<{ ok: boolean }>(`/api/admin/unit-profiles/${code}`, { method: 'DELETE' }),
    updateHospital: (id: string, body: { name: string; timezone: string }) =>
      request<{ ok: boolean }>(`/api/admin/structure/hospital/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    createBuilding: (body: NodeInput) =>
      request<{ ok: boolean; id: string }>('/api/admin/structure/buildings', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateBuilding: (id: string, body: NodeInput) =>
      request<{ ok: boolean; id: string }>(`/api/admin/structure/buildings/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteBuilding: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/structure/buildings/${id}`, { method: 'DELETE' }),
    createPole: (body: NodeInput) =>
      request<{ ok: boolean; id: string }>('/api/admin/structure/poles', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updatePole: (id: string, body: NodeInput) =>
      request<{ ok: boolean; id: string }>(`/api/admin/structure/poles/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deletePole: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/structure/poles/${id}`, { method: 'DELETE' }),
    createUnit: (body: NodeInput) =>
      request<{ ok: boolean; id: string }>('/api/admin/structure/units', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateUnit: (id: string, body: NodeInput) =>
      request<{ ok: boolean; id: string }>(`/api/admin/structure/units/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteUnit: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/structure/units/${id}`, { method: 'DELETE' }),
    createSpecialty: (body: NodeInput) =>
      request<{ ok: boolean; id: string }>('/api/admin/structure/specialties', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateSpecialty: (id: string, body: NodeInput) =>
      request<{ ok: boolean; id: string }>(`/api/admin/structure/specialties/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteSpecialty: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/structure/specialties/${id}`, { method: 'DELETE' }),
    bands: () => request<unknown[]>('/api/admin/bands'),
    createBand: (body: Record<string, unknown>) =>
      request<unknown>('/api/admin/bands', { method: 'POST', body: JSON.stringify(body) }),
    updateBand: (id: string, body: Record<string, unknown>) =>
      request<unknown>(`/api/admin/bands/${id}`, { method: 'PUT', body: JSON.stringify(body) }),
    deleteBand: (id: string) => request<unknown>(`/api/admin/bands/${id}`, { method: 'DELETE' }),
    validateBands: (body: Record<string, unknown>) =>
      request<unknown>('/api/admin/bands/validate', { method: 'POST', body: JSON.stringify(body) }),
    setCompatibility: (body: Record<string, unknown>) =>
      request<unknown>('/api/admin/compatibility', { method: 'PUT', body: JSON.stringify(body) }),
    setUnitCompat: (unitId: string, body: Record<string, unknown>) =>
      request<unknown>(`/api/admin/compat/unit/${unitId}`, { method: 'PUT', body: JSON.stringify(body) }),
    clearUnitCompat: (unitId: string, existing: string, incoming: string) =>
      request<unknown>(`/api/admin/compat/unit/${unitId}/${existing}/${incoming}`, { method: 'DELETE' }),
    setHardFlag: (body: Record<string, unknown>) =>
      request<unknown>('/api/admin/compat/hard', { method: 'PUT', body: JSON.stringify(body) }),
    getBranding: () => request<Branding>('/api/admin/settings/branding'),
    setBranding: (body: Branding) =>
      request<Branding>('/api/admin/settings/branding', { method: 'PUT', body: JSON.stringify(body) }),
    policy: () => request<PolicyView>('/api/admin/policy'),
    setGlobalPolicy: (body: Policy) =>
      request<EffectivePolicy>('/api/admin/policy/global', { method: 'PUT', body: JSON.stringify(body) }),
    setUnitPolicy: (unitId: string, body: Policy) =>
      request<EffectivePolicy>(`/api/admin/policy/unit/${unitId}`, { method: 'PUT', body: JSON.stringify(body) }),
    resetUnitPolicy: (unitId: string) =>
      request<unknown>(`/api/admin/policy/unit/${unitId}`, { method: 'DELETE' }),
    users: () => request<unknown[]>('/api/admin/users'),
    createUser: (body: Record<string, unknown>) =>
      request<unknown>('/api/admin/users', { method: 'POST', body: JSON.stringify(body) }),
    /**
     * Grant or revoke one account's right to export.
     *
     * The server refuses this for administrators — they hold export implicitly,
     * so the flag cannot restrict them, and pretending otherwise would let an
     * admin believe they had revoked something they had not.
     */
    setExportAllowed: (id: string, allowed: boolean) =>
      request<unknown>(`/api/admin/users/${encodeURIComponent(id)}/export`, {
        method: 'PUT',
        body: JSON.stringify({ allowed }),
      }),
    /**
     * The two vocabularies the hospital owns: why a bed can be blocked, and
     * what kinds of room it sits in. Both are lists of codes with three labels,
     * and both refuse to be deleted out from under the things that use them —
     * retiring is the supported way to stop offering an entry.
     */
    blockReasons: () => request<BlockReason[]>('/api/admin/block-reasons'),
    createBlockReason: (body: Record<string, unknown>) =>
      request<{ ok: boolean; id: string }>('/api/admin/block-reasons', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateBlockReason: (id: string, body: Record<string, unknown>) =>
      request<{ ok: boolean }>(`/api/admin/block-reasons/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteBlockReason: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/block-reasons/${id}`, { method: 'DELETE' }),
    roomTypes: () => request<RoomType[]>('/api/admin/room-types'),
    createRoomType: (body: Record<string, unknown>) =>
      request<{ ok: boolean; id: string }>('/api/admin/room-types', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateRoomType: (id: string, body: Record<string, unknown>) =>
      request<{ ok: boolean }>(`/api/admin/room-types/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteRoomType: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/room-types/${id}`, { method: 'DELETE' }),
    createRoom: (body: Record<string, unknown>) =>
      request<{ ok: boolean; id: string }>('/api/admin/structure/rooms', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    updateRoom: (id: string, body: Record<string, unknown>) =>
      request<{ ok: boolean }>(`/api/admin/structure/rooms/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteRoom: (id: string) =>
      request<{ ok: boolean }>(`/api/admin/structure/rooms/${id}`, { method: 'DELETE' }),
    beds: (room?: string) =>
      request<Bed[]>(`/api/admin/structure/beds${room ? `?room=${room}` : ''}`),
    // `label` and `count` are mutually exclusive — the server refuses a
    // body carrying both rather than guessing which request was meant.
    createBed: (body: Record<string, unknown>) =>
      request<{ ok: boolean; ids: string[] }>('/api/admin/structure/beds', {
        method: 'POST',
        body: JSON.stringify(body),
      }),
    // Omitting `grade_override` keeps the stored grade; sending it as
    // `null` drops the manual override back to the computed one.
    updateBed: (id: string, body: Record<string, unknown>) =>
      request<{ ok: boolean; id: string }>(`/api/admin/structure/beds/${id}`, {
        method: 'PUT',
        body: JSON.stringify(body),
      }),
    deleteBed: (id: string) =>
      request<{ ok: boolean; blocks_removed: number }>(
        `/api/admin/structure/beds/${id}`,
        { method: 'DELETE' },
      ),
    audit: (limit = 100) => request<unknown[]>(`/api/admin/audit?limit=${limit}`),
  },

  /**
   * The demo/prospect funnel and product feedback.
   *
   * Every one of these is refused by the server once the installation carries
   * the one-way production marker; `status` is how the UI learns whether to
   * render the request form and feedback button at all.
   */
  funnel: {
    /** What the current installation allows. Public, no session needed. */
    status: () => request<FunnelStatus>('/api/funnel-status'),

    /** Ask for a hosted demo. Persists the prospect, then provisions it. */
    requestDemo: (body: { hospital_name: string; email: string; locale?: string }) =>
      request<DemoRequestResult>('/api/demo-request', {
        method: 'POST',
        body: JSON.stringify(body),
      }),

    /** A comment or improvement request. */
    feedback: (body: {
      category: 'comment' | 'improvement';
      message: string;
      hospital_name?: string;
      email?: string;
      source?: string;
    }) =>
      request<{ ok: boolean }>('/api/feedback', {
        method: 'POST',
        body: JSON.stringify(body),
      }),

    // -- Admin half ----------------------------------------------------------

    prospects: () => request<Prospect[]>('/api/admin/prospects'),
    setProspectStatus: (id: string, status: string, notes?: string) =>
      request<{ ok: boolean }>(`/api/admin/prospects/${id}/status`, {
        method: 'PUT',
        body: JSON.stringify({ status, notes }),
      }),
    /**
     * Repair a failed credential email. The server rotates every demo
     * password and mails the new credentials; nothing returns over HTTP.
     */
    resendProspectEmail: (id: string) =>
      request<{ ok: boolean; email_sent: boolean; error: string | null }>(
        `/api/admin/prospects/${id}/resend`,
        { method: 'POST' },
      ),
    feedbackList: () => request<FeedbackItem[]>('/api/admin/feedback'),
    setFeedbackStatus: (id: string, status: string, note?: string) =>
      request<{ ok: boolean }>(`/api/admin/feedback/${id}/status`, {
        method: 'PUT',
        body: JSON.stringify({ status, note }),
      }),
    /**
     * CSV download URLs. These are plain same-origin GETs that ride the
     * session cookie, so they can be handed straight to an anchor.
     */
    prospectCsvUrl: () => apiPath('/api/admin/prospects/export'),
    feedbackCsvUrl: () => apiPath('/api/admin/feedback/export'),
  },

  /**
   * Export and import.
   *
   * The download cannot be an `<a href="/api/export/patients">`: an anchor is
   * a top-level navigation, not a same-origin fetch, and the bytes would land
   * in the browser's own download chrome where the app cannot check the status
   * or show the server's reason. The bytes are pulled with `fetch` and handed
   * to the DOM as an object URL — the session rides on the httpOnly cookie.
   */
  data: {
    /** What this caller may export, with row counts. */
    registry: () => request<ExportDataset[]>('/api/export'),

    /**
     * Pull one dataset and hand back the bytes.
     *
     * `units` narrows to a set of units on top of the caller's own scope.
     * `undefined` means no narrowing: the server applies the caller's
     * visible units, which is what an unfiltered screen means.
     */
    exportBlobUrl: async (dataset: string, units?: string[]): Promise<Blob> => {
      const res = await fetch(
        apiPath(
          `/api/export/${encodeURIComponent(dataset)}${qs({
            units: units && units.length > 0 ? units.join(',') : undefined,
          })}`,
        ),
        { credentials: 'same-origin' },
      );
      if (res.status === 401) {
        setCsrf(null);
        throw new ApiError(401, 'unauthenticated', 'Your session has expired.');
      }
      if (!res.ok) {
        // The body is a JSON error, not a CSV; surface its message rather
        // than letting the caller download a file full of an error string.
        let message = `HTTP ${res.status}`;
        try {
          const j = JSON.parse(await res.text());
          message = j?.message ?? message;
        } catch {
          /* not JSON — keep the status */
        }
        throw new ApiError(res.status, 'export_error', message);
      }
      return res.blob();
    },

    /**
     * Import a registry CSV. Dry run unless told otherwise, matching the
     * server's own default: a forgotten parameter must not write.
     */
    importCsv: (dataset: string, csv: string, dryRun = true) =>
      request<ImportReport>(`/api/import/${encodeURIComponent(dataset)}?dry_run=${dryRun}`, {
        method: 'POST',
        body: csv,
        headers: { 'content-type': 'text/csv; charset=utf-8' },
      }),
  },
};
