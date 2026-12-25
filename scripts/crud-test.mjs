#!/usr/bin/env node
/**
 * CRUD test harness for the whole API surface.
 *
 * Run it against a throwaway database, never the demo:
 *
 *   docker exec pm-dev-db psql -U pm -d postgres \
 *     -c "DROP DATABASE IF EXISTS pm_crud_test;" -c "CREATE DATABASE pm_crud_test OWNER pm;"
 *   docker run --rm -v pm-cargo-target:/target pm-builder \
 *     /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
 *     --database-url postgres://pm:pm-dev@host.docker.internal:5433/pm_crud_test \
 *     seed --demo --force
 *   docker run -d --name pm-crud-test -p 8446:8446 -v pm-cargo-target:/target pm-builder \
 *     /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
 *     --database-url postgres://pm:pm-dev@host.docker.internal:5433/pm_crud_test \
 *     --bind 0.0.0.0:8446 serve --no-migrate --http
 *   node scripts/crud-test.mjs
 *
 * Why a throwaway database rather than the demo: most of what this harness does
 * is write, and a stay that is discharged leaves a cleaning job behind, and a
 * work order lays a verrou on a bed. There is no delete endpoint for any of
 * it, so a harness run against the demo would leave the demo wrong. Seeding a
 * fresh database also exercises the migration and seed path, which is the
 * first thing a real hospital's install does and the thing least covered by
 * any other test here.
 *
 * Reading the results: a case marked GAP is not a failing test, it is a
 * function the API does not expose. Those are reported in the same table
 * because "we cannot update a patient" is a finding about the product, and a
 * plan that only lists what works is not much of a plan.
 */

import { crc32, deflateSync } from 'node:zlib';

const BASE = process.env.PM_BASE_URL || 'http://127.0.0.1:8446';

/** The seeded accounts, each picked for the one thing it proves about permissions. */
const ACCOUNTS = {
  admin: ['demo-admin', 'admin-libre-2026'],
  coord: ['demo-car-coord', 'coordinator-libre-2026'],
  beds: ['demo-lit-manager', 'beds-libre-2026'],
  viewer: ['demo-viewer', 'viewer-libre-2026'],
  tech: ['demo-tech', 'technique-libre-2026'],
  catering: ['demo-catering', 'cuisine-libre-2026'],
  crew: ['demo-driver', 'transport-libre-2026'],
  reception: ['demo-reception', 'accueil-libre-2026'],
  svc: ['svc', 'services-libre-2026'],
  crisis: ['crisis', 'crise-libre-2026'],
  recall: ['recall', 'rappel-libre-2026'],
};

const tokens = new Map();
async function login(who) {
  if (tokens.has(who)) return tokens.get(who);
  const [username, password] = ACCOUNTS[who];
  const res = await fetch(`${BASE}/api/auth/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ username, password }),
  });
  if (!res.ok) throw new Error(`login failed for ${username}: ${res.status} ${await res.text()}`);
  const { token } = await res.json();
  tokens.set(who, token);
  return token;
}

/** One HTTP call as one actor. Returns the status, the parsed body and the message. */
async function call(who, method, path, body) {
  const headers = {};
  if (who) headers.authorization = `Bearer ${await login(who)}`;
  if (body !== undefined) headers['content-type'] = 'application/json';
  const res = await fetch(BASE + path, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let json = null;
  try {
    json = JSON.parse(text);
  } catch {
    /* axum's own rejections are text/plain, not the {code,message} envelope */
  }
  return { status: res.status, json, text, msg: json?.message ?? text };
}

function assert(cond, msg) {
  if (!cond) throw new Error(msg);
}
function status(r, expected) {
  assert(
    r.status === expected,
    `expected HTTP ${expected}, got ${r.status}${r.msg ? ` — ${r.msg}` : ''}`,
  );
}
function msgHas(r, needle) {
  const m = String(r.msg ?? '');
  assert(
    m.toLowerCase().includes(needle.toLowerCase()),
    `expected the message to contain "${needle}", got "${m}"`,
  );
}
function present(value, what) {
  assert(value !== undefined && value !== null, `${what} is missing`);
}

const results = [];
let GROUP = 'general';
function group(name) {
  GROUP = name;
}
async function it(name, fn) {
  try {
    await fn();
    results.push({ g: GROUP, n: name, ok: true });
  } catch (e) {
    results.push({ g: GROUP, n: name, ok: false, err: e.message });
  }
}
/** A function the API does not expose. Reported, not failed. */
async function gap(name, why) {
  results.push({ g: GROUP, n: name, ok: null, err: why });
}

/**
 * A fresh tag per run.
 *
 * The harness creates the same kinds of things every time — a building, a
 * unit, a patient, a user — and the database will not have two of them. A
 * fixed tag made the second run of the evening report a wall of 409s that
 * looked like regressions and were only the last run still sitting there.
 * The prefix stays constant so the search tests still have something to
 * search for.
 */
const Z = `ZZTEST${Math.random().toString(36).slice(2, 6).toUpperCase()}`;
const iso = (d) => new Date(d).toISOString();
const day = (offset) => new Date(Date.now() + offset * 86400000).toISOString().slice(0, 10);

/**
 * A bed that is free for a window, taken from the availability engine rather
 * than the live cockpit.
 *
 * The cockpit answers "what is true right now", and admitting at an hour in
 * the future against that answer is how you write a test that fails for the
 * wrong reason: the bed is free at the moment you read it and already
 * committed over the moment you write to. Availability is the same question
 * the admission itself gets checked against, so the fixture and the
 * assertion agree instead of arguing.
 */
async function freeBedFor(from, to) {
  const r = await call(
    'coord',
    'GET',
    `/api/availability?from=${encodeURIComponent(iso(from))}&to=${encodeURIComponent(iso(to))}`,
  );
  status(r, 200);
  const beds = r.json?.results ?? [];
  assert(beds.length > 0, `no bed is free between ${iso(from)} and ${iso(to)}`);
  return beds[0];
}

/**
 * A bed this patient can actually be admitted to.
 *
 * Availability answers "is the bed free". The evaluator answers "can this
 * person go there". Those are not the same question, and taking the first
 * answer for the second made the harness depend on which room the grade sort
 * happened to put first: a free bed in a same-sex room already holding a
 * patient of the other sex is free and forbidden at the same time, and
 * `sex_mismatch` is an admin-only override, so a coordinator cannot
 * acknowledge their way out of it.
 */
async function admissibleBed(patientId, from, to) {
  const r = await call(
    'coord',
    'GET',
    `/api/availability?from=${encodeURIComponent(iso(from))}&to=${encodeURIComponent(iso(to))}`,
  );
  status(r, 200);
  const tried = [];
  for (const bed of r.json?.results ?? []) {
    const ev = await call('coord', 'POST', '/api/stays/evaluate', {
      patient_id: patientId,
      bed_id: bed.bed_id,
      planned_start: iso(from),
      planned_end: iso(to),
    });
    if (ev.status === 200 && (ev.json.forbidden ?? []).length === 0) {
      return { bed, ack: ev.json.needs_acknowledgement ?? [], tried: tried.length };
    }
    tried.push(`${bed.bed_label}:${(ev.json?.forbidden ?? []).join('/')}`);
  }
  throw new Error(`no bed in the window admits this patient — tried ${tried.length}`);
}

async function main() {
  const ctx = {};

  // The admission window. Everything that admits, orders a tray against, or
  // discharges uses this one pair so the fixtures cannot drift apart.
  ctx.start = Date.now() + 3600000;
  ctx.end = ctx.start + 3 * 3600000;

  // ---- fixtures read from the seeded world -------------------------------
  const boot = (await call('admin', 'GET', '/api/bootstrap')).json;
  ctx.units = boot.units;
  ctx.unit = boot.units[0];
  const cock = (await call('admin', 'GET', '/api/cockpit')).json;
  const allBeds = cock.boards.flatMap((b) => b.rooms.flatMap((r) => r.beds.map((x) => ({ ...x, unit_id: b.unit_id, unit_name: b.name, room_id: r.room_id, room_label: r.label }))));
  ctx.occupiedBed = allBeds.find((b) => b.state === 'occupied');
  const pats = (await call('admin', 'GET', '/api/patients?limit=50')).json;
  const patArr = Array.isArray(pats) ? pats : pats.results;
  ctx.patient = patArr[0];

  assert(ctx.unit, 'no units in bootstrap');
  assert(ctx.occupiedBed, 'no occupied bed in the seeded cockpit');
  assert(ctx.patient, 'no seeded patient');

  // A reason code that actually exists in the seeded registry, so the block
  // tests exercise the lookup rather than tripping over a made-up code.
  const reasons = (await call('coord', 'GET', '/api/block-reasons')).json;
  const reasonList = Array.isArray(reasons) ? reasons : (reasons?.reasons ?? []);
  assert(reasonList.length > 0, 'the block-reason registry is empty');
  ctx.reasonCode = reasonList[0].code;

  // =====================================================================
  group('auth');
  await it('login issues a token', async () => {
    status(await call('admin', 'GET', '/api/auth/me'), 200);
  });
  await it('bad password is refused without revealing the account', async () => {
    const res = await fetch(`${BASE}/api/auth/login`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ username: 'demo-admin', password: 'wrong' }),
    });
    const j = await res.json();
    status({ status: res.status, msg: j.message }, 401);
    msgHas({ msg: j.message }, 'invalid username or password');
  });
  await it('unknown user gets the same message as a bad password', async () => {
    const res = await fetch(`${BASE}/api/auth/login`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ username: 'nobody-here', password: 'whatever' }),
    });
    const j = await res.json();
    status({ status: res.status, msg: j.message }, 401);
    msgHas({ msg: j.message }, 'invalid username or password');
  });
  await it('me without a token is 401', async () => {
    status(await call(null, 'GET', '/api/auth/me'), 401);
  });

  // =====================================================================
  group('structure');
  await it('create building', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/buildings', {
      parent_id: ctx.units[0].hospital_id ?? undefined,
      name: `${Z} Building`,
      code: `${Z}B`,
    });
    status(r, 200);
    present(r.json?.id, 'building id');
    ctx.building = r.json.id;
  });
  await it('create pole under the building', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/poles', {
      parent_id: ctx.building,
      name: `${Z} Pole`,
      code: `${Z}P`,
    });
    status(r, 200);
    ctx.pole = r.json.id;
  });
  await it('create unit under the pole', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/units', {
      parent_id: ctx.pole,
      name: `${Z} Unit`,
      code: `${Z}U`,
    });
    status(r, 200);
    ctx.unitNew = r.json.id;
  });
  await it('the new branch appears in the tree', async () => {
    const tree = await call('admin', 'GET', '/api/admin/structure');
    status(tree, 200);
    const flat = JSON.stringify(tree.json);
    msgHas({ msg: flat }, `${Z} Unit`);
  });
  await it('rename the unit', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/units/${ctx.unitNew}`, {
      name: `${Z} Unit Renamed`,
      code: `${Z}U`,
    });
    status(r, 200);
  });
  await it('a pole with a unit inside refuses to be deleted', async () => {
    const r = await call('admin', 'DELETE', `/api/admin/structure/poles/${ctx.pole}`);
    assert(r.status >= 400, `expected the delete to be refused, got ${r.status}`);
  });
  await it('a non-admin cannot create a building', async () => {
    const r = await call('coord', 'POST', '/api/admin/structure/buildings', {
      name: `${Z} No`,
      code: `${Z}NO`,
    });
    status(r, 403);
  });

  // =====================================================================
  group('specialties');
  await it('create specialty', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/specialties', {
      code: `${Z}SP`,
      name: `${Z} Specialty`,
    });
    status(r, 200);
    ctx.specialty = r.json.id;
  });
  await it('duplicate code is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/specialties', {
      code: `${Z}SP`,
      name: 'again',
    });
    assert(r.status === 409 || r.status === 400, `expected 409/400, got ${r.status}`);
  });
  await it('rename specialty', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/specialties/${ctx.specialty}`, {
      code: `${Z}SP`,
      name: `${Z} Specialty Renamed`,
    });
    status(r, 200);
  });

  // =====================================================================
  group('room types');
  await it('create a room type', async () => {
    const r = await call('admin', 'POST', '/api/admin/room-types', {
      code: `${Z}rt`,
      name: `${Z} Room Type`,
      min_beds: 2,
      max_beds: 4,
      grade_delta: 0,
    });
    status(r, 200);
    ctx.roomType = r.json?.id ?? ctx.roomType;
  });
  await it('min above max is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/room-types', {
      code: `${Z}bad`,
      name: 'bad',
      min_beds: 5,
      max_beds: 2,
    });
    assert(r.status === 400, `expected 400, got ${r.status} — ${r.msg}`);
  });
  await it('a type in use by rooms refuses deletion and says how many', async () => {
    const r = await call('admin', 'DELETE', '/api/admin/room-types/simple');
    assert(r.status >= 400, `expected the delete to be refused, got ${r.status}`);
  });
  await it('a non-admin cannot create a type', async () => {
    const r = await call('coord', 'POST', '/api/admin/room-types', {
      code: `${Z}no`,
      name: 'no',
      min_beds: 1,
      max_beds: 1,
    });
    status(r, 403);
  });

  // =====================================================================
  group('block reasons');
  await it('create a block reason', async () => {
    const r = await call('admin', 'POST', '/api/admin/block-reasons', {
      code: `${Z}br`,
      label: `${Z} Blocked For Testing`,
      kind: 'maintenance',
    });
    status(r, 200);
  });
  await it('duplicate reason code is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/block-reasons', {
      code: `${Z}br`,
      label: 'again',
    });
    assert(r.status === 409 || r.status === 400, `expected 409/400, got ${r.status}`);
  });
  await it('a coordinator can read the reasons to place a block', async () => {
    const r = await call('coord', 'GET', '/api/block-reasons');
    status(r, 200);
    assert(Array.isArray(r.json), 'expected a list');
  });
  await it('a coordinator cannot edit the registry', async () => {
    const r = await call('coord', 'POST', '/api/admin/block-reasons', {
      code: `${Z}no`,
      label: 'no',
    });
    status(r, 403);
  });

  // =====================================================================
  group('rooms');
  await it('create a room with a known type', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z} Room`,
      type_code: 'simple',
      capacity: 1,
    });
    status(r, 200);
    present(r.json?.id, 'room id');
    ctx.room = r.json.id;
  });
  await it('an unknown type_code is refused rather than quietly ignored', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z} Ghost Type`,
      type_code: 'single',
      capacity: 1,
    });
    assert(
      r.status === 400 || r.status === 404,
      `an unknown type should not create a room, got ${r.status}`,
    );
  });
  await it('a capacity of 0 is refused with a range, not a 500', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z} Zero`,
      capacity: 0,
    });
    status(r, 400);
    msgHas(r, 'between 1 and 24');
  });
  await it('a capacity of 25 is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z} TwentyFive`,
      capacity: 25,
    });
    status(r, 400);
  });
  await it('a type that contradicts the capacity is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z} Mismatch`,
      type_code: 'simple',
      capacity: 3,
    });
    status(r, 400);
    msgHas(r, 'holds 1 bed, not 3');
  });
  await it('a valid typed room is created', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z} Double`,
      type_code: 'double',
      capacity: 2,
    });
    status(r, 200);
    ctx.room = r.json.id;
  });
  await it('renaming a room does not wipe its type', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/rooms/${ctx.room}`, {
      name: `${Z} Double Renamed`,
    });
    status(r, 200);
    const tree = JSON.stringify((await call('admin', 'GET', '/api/admin/structure')).json);
    assert(tree.includes(`${Z} Double Renamed`), 'the rename did not land');
  });
  await it('a capacity the room contradicts is refused on update too', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/rooms/${ctx.room}`, {
      name: `${Z} Double Renamed`,
      capacity: 3,
    });
    status(r, 400);
  });

  // =====================================================================
  group('beds');
  await it('a room to lay beds in', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z}B9`,
      capacity: 3,
    });
    status(r, 200);
    ctx.bedRoom = r.json.id;
  });
  await it('lay three beds with one call', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom,
      count: 3,
    });
    status(r, 200);
    present(r.json?.ids, 'bed ids');
    assert(r.json.ids.length === 3, `expected 3 ids, got ${JSON.stringify(r.json.ids)}`);
    ctx.bedA = r.json.ids[0];
    ctx.bedB = r.json.ids[1];
  });
  await it('the labels follow the seed convention, lettered off the room', async () => {
    const r = await call('admin', 'GET', `/api/admin/structure/beds?room=${ctx.bedRoom}`);
    status(r, 200);
    const labels = r.json.map((b) => b.label);
    assert(
      JSON.stringify(labels) === JSON.stringify([`${Z}B9A`, `${Z}B9B`, `${Z}B9C`]),
      `expected the room label lettered A/B/C, got ${JSON.stringify(labels)}`,
    );
  });
  await it('a fourth bed is refused — the room holds three', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom,
      label: `${Z}B9D`,
    });
    status(r, 400);
    msgHas(r, 'holds 3');
  });
  await it('a single bed with a label of its own', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unit.id,
      name: `${Z}B8`,
      capacity: 2,
    });
    status(r, 200);
    ctx.bedRoom2 = r.json.id;
    const b = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom2,
      label: `${Z}B8-ISO`,
    });
    status(b, 200);
    ctx.namedBed = b.json.ids[0];
  });
  await it('a label already taken in that room is a conflict', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom2,
      label: `${Z}B8-ISO`,
    });
    status(r, 409);
  });
  await it('neither a label nor a count is refused, not guessed', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom2,
    });
    status(r, 400);
  });
  await it('both a label and a count is refused, not guessed', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom2,
      label: 'whatever',
      count: 2,
    });
    status(r, 400);
  });
  await it('a grade override outside the scale is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom2,
      label: `${Z}B99`,
      grade_override: 99,
    });
    status(r, 400);
    msgHas(r, 'grade_override');
  });
  await it('an override lands, and an explicit null clears it again', async () => {
    const set = await call('admin', 'PUT', `/api/admin/structure/beds/${ctx.bedA}`, {
      grade_override: 1,
    });
    status(set, 200);
    const mid = await call('admin', 'GET', `/api/admin/structure/beds?room=${ctx.bedRoom}`);
    const withOverride = mid.json.find((b) => b.id === ctx.bedA);
    assert(
      withOverride.grade_override === 1,
      `the override did not land: ${JSON.stringify(withOverride)}`,
    );

    const clr = await call('admin', 'PUT', `/api/admin/structure/beds/${ctx.bedA}`, {
      grade_override: null,
    });
    status(clr, 200);
    const after = await call('admin', 'GET', `/api/admin/structure/beds?room=${ctx.bedRoom}`);
    const cleared = after.json.find((b) => b.id === ctx.bedA);
    assert(
      cleared.grade_override === null,
      `null did not clear the override, it still reads ${JSON.stringify(cleared.grade_override)}`,
    );

    const re = await call('admin', 'PUT', `/api/admin/structure/beds/${ctx.bedA}`, {
      grade_override: 4,
    });
    status(re, 200);
    const kept = await call('admin', 'PUT', `/api/admin/structure/beds/${ctx.bedA}`, {
      label: `${Z}B9A-renamed`,
    });
    status(kept, 200);
    const still = await call('admin', 'GET', `/api/admin/structure/beds?room=${ctx.bedRoom}`);
    const survivor = still.json.find((b) => b.id === ctx.bedA);
    assert(
      survivor.grade_override === 4,
      `the override was wiped by a rename that never mentioned it, it reads ${JSON.stringify(
        survivor.grade_override,
      )}`,
    );
  });
  await it('a bed that is not there is a 404 on update', async () => {
    const r = await call(
      'admin',
      'PUT',
      '/api/admin/structure/beds/00000000-0000-0000-0000-000000000000',
      { label: 'ghost' },
    );
    status(r, 404);
  });
  await it('a coordinator cannot lay a bed', async () => {
    const r = await call('coord', 'POST', '/api/admin/structure/beds', {
      room_id: ctx.bedRoom,
      count: 1,
    });
    status(r, 403);
  });
  await it('a viewer cannot read the bed list either', async () => {
    // Nothing enforces the /api/admin prefix from the nest — every handler
    // in that module guards itself. A read left unguarded is a read any
    // login can make, grades included, so the guard belongs here and the
    // test belongs with it.
    const r = await call('viewer', 'GET', '/api/admin/structure/beds');
    status(r, 403);
  });
  await it('an unused bed deletes cleanly', async () => {
    const r = await call('admin', 'DELETE', `/api/admin/structure/beds/${ctx.bedB}`);
    status(r, 200);
  });
  await it('deleting a bed that is already gone is a 404', async () => {
    const r = await call('admin', 'DELETE', `/api/admin/structure/beds/${ctx.bedB}`);
    status(r, 404);
  });

  // =====================================================================
  group('unit profiles');
  await it('the profile registry answers with its defaults', async () => {
    const r = await call('admin', 'GET', '/api/admin/unit-profiles');
    status(r, 200);
    const codes = (r.json ?? []).map((p) => p.code);
    assert(
      codes.includes('general') && codes.includes('ehpad'),
      `expected general and ehpad, got ${JSON.stringify(codes)}`,
    );
    const ehpad = r.json.find((p) => p.code === 'ehpad');
    assert(ehpad.attrs.quiet === true, `ehpad should default quiet: ${JSON.stringify(ehpad.attrs)}`);
  });
  await it('a non-admin cannot read the profile registry', async () => {
    status(await call('viewer', 'GET', '/api/admin/unit-profiles'), 403);
  });
  await it('an unknown profile is refused by name, not by the FK', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/units/${ctx.unitNew}`, {
      name: `${Z} Unit`,
      profile_code: 'teleportation',
    });
    status(r, 400);
    msgHas(r, 'unit profile');
  });
  await it('a profile becomes the ward baseline for rooms that do not override', async () => {
    status(
      await call('admin', 'PUT', `/api/admin/structure/units/${ctx.unitNew}`, {
        name: `${Z} Unit`,
        profile_code: 'ehpad',
      }),
      200,
    );
    const room = await call('admin', 'POST', '/api/admin/structure/rooms', {
      parent_id: ctx.unitNew,
      name: `${Z}ProfileRoom`,
      capacity: 1,
    });
    status(room, 200);
    ctx.profileRoom = room.json.id;
    status(
      await call('admin', 'POST', '/api/admin/structure/beds', {
        room_id: ctx.profileRoom,
        count: 1,
      }),
      200,
    );

    const supply = await call('admin', 'GET', `/api/forecast/supply?unit_id=${ctx.unitNew}`);
    status(supply, 200);
    const bed = (supply.json.beds ?? []).find((b) => b.room_id === ctx.profileRoom);
    present(bed, 'the inheriting room should appear in supply');
    assert(bed.attributes.quiet === true, `quiet should be inherited: ${bed.attributes.quiet}`);
    assert(
      bed.attributes.near_nurses_base === true,
      'near_nurses_base should be inherited too',
    );
  });
  await it('a room override wins, and a null override returns to inherited', async () => {
    status(
      await call('admin', 'PUT', `/api/admin/structure/rooms/${ctx.profileRoom}`, {
        name: `${Z}ProfileRoom`,
        attributes: { quiet: false },
      }),
      200,
    );
    let supply = await call('admin', 'GET', `/api/forecast/supply?unit_id=${ctx.unitNew}`);
    let bed = (supply.json.beds ?? []).find((b) => b.room_id === ctx.profileRoom);
    assert(bed.attributes.quiet === false, 'the room override should win');
    assert(
      bed.attributes.private_bath === true,
      `untouched attributes still inherit: ${bed.attributes.private_bath}`,
    );

    status(
      await call('admin', 'PUT', `/api/admin/structure/rooms/${ctx.profileRoom}`, {
        name: `${Z}ProfileRoom`,
        attributes: { quiet: null },
      }),
      200,
    );
    supply = await call('admin', 'GET', `/api/forecast/supply?unit_id=${ctx.unitNew}`);
    bed = (supply.json.beds ?? []).find((b) => b.room_id === ctx.profileRoom);
    assert(bed.attributes.quiet === true, 'a null override should fall back to inherited');
  });
  await it('renaming a room does not wipe its attribute overrides', async () => {
    // Put an explicit override in place, then rename without sending
    // `attributes`. The override has to survive: an absent field means "keep",
    // the same rule every other nullable column follows.
    status(
      await call('admin', 'PUT', `/api/admin/structure/rooms/${ctx.profileRoom}`, {
        name: `${Z}ProfileRoom`,
        attributes: { quiet: false },
      }),
      200,
    );
    status(
      await call('admin', 'PUT', `/api/admin/structure/rooms/${ctx.profileRoom}`, {
        name: `${Z}ProfileRoom2`,
      }),
      200,
    );
    const supply = await call('admin', 'GET', `/api/forecast/supply?unit_id=${ctx.unitNew}`);
    const bed = (supply.json.beds ?? []).find((b) => b.room_id === ctx.profileRoom);
    assert(bed.room_label === `${Z}ProfileRoom2`, 'the rename should land');
    assert(bed.attributes.quiet === false, 'a rename must not reset the override');
  });

  await it('a profile can be created, and unknown attributes are refused by name', async () => {
    const bad = await call('admin', 'POST', '/api/admin/unit-profiles', {
      code: `${Z}bad`,
      labels: { fr: 'Mauvais' },
      attrs: { teleportation: true },
    });
    status(bad, 400);
    msgHas(bad, 'unknown room attribute');

    const ok = await call('admin', 'POST', '/api/admin/unit-profiles', {
      code: `${Z}usld`,
      labels: { fr: 'USLD de test' },
      attrs: { quiet: true, near_nurses_base: true },
    });
    status(ok, 200);
    ctx.newProfile = ok.json.code;
  });
  await it('a profile stores its matching policy, and a malformed one is refused', async () => {
    const bad = await call('admin', 'POST', '/api/admin/unit-profiles', {
      code: `${Z}badp`,
      labels: { fr: 'Politique invalide' },
      policy: { escalate: { mixed_age_bands: 'hard' } },
    });
    status(bad, 400);
    msgHas(bad, 'invalid placement policy');

    const ok = await call('admin', 'POST', '/api/admin/unit-profiles', {
      code: `${Z}policy`,
      labels: { fr: 'Politique de test' },
      policy: {
        weights: { same_unit: 0 },
        escalate: { mixed_age_bands: 'block' },
        ignore: ['move_fatigue'],
      },
    });
    status(ok, 200);

    const list = await call('admin', 'GET', '/api/admin/unit-profiles');
    const row = (list.json ?? []).find((p) => p.code === ok.json.code);
    present(row, 'the policy profile should be listed');
    assert(row.policy.weights.same_unit === 0, `weights not stored: ${JSON.stringify(row.policy)}`);
    assert(
      row.policy.escalate.mixed_age_bands === 'block',
      `escalation not stored: ${JSON.stringify(row.policy)}`,
    );
    assert(
      Array.isArray(row.policy.ignore) && row.policy.ignore.includes('move_fatigue'),
      'ignore list not stored',
    );

    status(await call('admin', 'DELETE', `/api/admin/unit-profiles/${ok.json.code}`), 200);
  });
  await it('a duplicate profile code is a conflict', async () => {
    const r = await call('admin', 'POST', '/api/admin/unit-profiles', {
      code: ctx.newProfile,
      labels: { fr: 'Doublon' },
    });
    status(r, 409);
  });
  await it('the default profile cannot be deleted', async () => {
    const r = await call('admin', 'DELETE', '/api/admin/unit-profiles/general');
    status(r, 400);
    msgHas(r, 'default');
  });
  await it('a profile a unit still points at cannot be deleted, and can once released', async () => {
    status(
      await call('admin', 'PUT', `/api/admin/structure/units/${ctx.unitNew}`, {
        name: `${Z} Unit`,
        profile_code: ctx.newProfile,
      }),
      200,
    );
    const blocked = await call('admin', 'DELETE', `/api/admin/unit-profiles/${ctx.newProfile}`);
    status(blocked, 409);

    status(
      await call('admin', 'PUT', `/api/admin/structure/units/${ctx.unitNew}`, {
        name: `${Z} Unit`,
        profile_code: 'general',
      }),
      200,
    );
    status(await call('admin', 'DELETE', `/api/admin/unit-profiles/${ctx.newProfile}`), 200);
  });

  // =====================================================================
  group('blocks');
  await it('place a block on a bed', async () => {
    const bed = await freeBedFor(ctx.start, ctx.end);
    ctx.blockBed = bed;
    const r = await call('coord', 'POST', '/api/blocks', {
      bed_id: bed.bed_id,
      kind: 'maintenance',
      reason_code: ctx.reasonCode,
      reason: 'placed by the CRUD harness',
      starts_at: iso(ctx.start),
      ends_at: iso(ctx.end),
    });
    status(r, 200);
    present(r.json?.id, 'block id');
    ctx.block = r.json.id;
  });
  await it('a missing kind is refused — kind is technical, not a label', async () => {
    const r = await call('coord', 'POST', '/api/blocks', {
      bed_id: ctx.blockBed.bed_id,
      reason_code: ctx.reasonCode,
      starts_at: iso(ctx.start),
      ends_at: iso(ctx.end),
    });
    status(r, 422);
  });
  await it('an unknown reason is refused by name', async () => {
    const r = await call('coord', 'POST', '/api/blocks', {
      bed_id: ctx.blockBed.bed_id,
      kind: 'maintenance',
      reason_code: 'NOT_A_REAL_REASON',
      starts_at: iso(ctx.start),
      ends_at: iso(ctx.end),
    });
    status(r, 400);
    msgHas(r, 'is not a block reason this hospital knows');
  });
  await it('the block shows up in the list of upcoming blocks', async () => {
    // The block starts at the admission window's hour, which is ahead of
    // now, so `active` is the wrong question — it is `upcoming` that should
    // answer it. Asking the wrong one is how a working feature reads broken.
    const r = await call('coord', 'GET', '/api/blocks?state=upcoming');
    status(r, 200);
    const rows = Array.isArray(r.json) ? r.json : (r.json?.blocks ?? []);
    assert(
      rows.some((b) => b.id === ctx.block),
      'the block just placed is not listed as upcoming',
    );
  });
  await it('the placer may lift it', async () => {
    const r = await call('coord', 'POST', `/api/blocks/${ctx.block}/lift`);
    status(r, 200);
  });
  await it('lifting twice is a 404', async () => {
    const r = await call('coord', 'POST', `/api/blocks/${ctx.block}/lift`);
    status(r, 404);
  });

  // =====================================================================
  group('patients');
  await it('create a patient', async () => {
    const r = await call('admin', 'POST', '/api/patients', {
      external_ref: `${Z}-P1`,
      first_name: 'Test',
      last_name: 'Person',
      sex: 'female',
      birth_date: '1970-04-01',
      mobility_level: 'autonomous',
    });
    status(r, 200);
    ctx.zzPatient = r.json;
  });
  await it('a duplicate reference is refused', async () => {
    const r = await call('admin', 'POST', '/api/patients', {
      external_ref: `${Z}-P1`,
      first_name: 'Dup',
      last_name: 'Licate',
      sex: 'male',
      birth_date: '1971-01-01',
    });
    status(r, 409);
    msgHas(r, 'already used');
  });
  await it('read the patient back', async () => {
    const r = await call('admin', 'GET', `/api/patients/${ctx.zzPatient.id}`);
    status(r, 200);
    assert(r.json.external_ref === `${Z}-P1`, 'wrong patient came back');
  });
  await it('search finds the patient', async () => {
    const r = await call('admin', 'GET', '/api/patients?q=ZZTEST');
    status(r, 200);
    const arr = Array.isArray(r.json) ? r.json : r.json.results;
    assert(arr.some((p) => p.external_ref === `${Z}-P1`), 'search missed the new patient');
  });
  await it('correct a misspelled name', async () => {
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      last_name: 'Person-Corrected',
    });
    status(r, 200);
    assert(
      r.json.last_name === 'Person-Corrected',
      `the correction did not land, the record reads "${r.json.last_name}"`,
    );
  });
  await it('a field that was not sent keeps what was stored', async () => {
    const r = await call('admin', 'GET', `/api/patients/${ctx.zzPatient.id}`);
    status(r, 200);
    assert(r.json.first_name === 'Test', `first_name was blanked to "${r.json.first_name}"`);
    assert(r.json.sex === 'female', `sex moved to "${r.json.sex}"`);
    assert(r.json.birth_date === '1970-04-01', `birth_date moved to "${r.json.birth_date}"`);
    assert(
      r.json.mobility_level === 'autonomous',
      `mobility was reset to "${r.json.mobility_level}"`,
    );
  });
  await it('a blank name is refused rather than stored', async () => {
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      last_name: '   ',
    });
    status(r, 400);
  });
  await it('a reference another patient already holds is refused', async () => {
    const other = await call('admin', 'POST', '/api/patients', {
      external_ref: `${Z}-P2`,
      first_name: 'Other',
      last_name: 'Person',
      sex: 'male',
      birth_date: '1980-02-02',
    });
    status(other, 200);
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      external_ref: `${Z}-P2`,
    });
    status(r, 409);
    msgHas(r, 'already used');
  });
  await it('an unknown mobility level is refused, not defaulted', async () => {
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      mobility_level: 'levitating',
    });
    status(r, 400);
  });
  await it('a phone number can be set, then cleared with an explicit null', async () => {
    const set = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      phone: '06 12 34 56 78',
    });
    status(set, 200);
    assert(
      set.json.phone === '06 12 34 56 78',
      `the phone number did not land, the record reads ${JSON.stringify(set.json.phone)}`,
    );
    const clr = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, { phone: null });
    status(clr, 200);
    assert(
      clr.json.phone === null,
      `null did not clear the phone number, it still reads ${JSON.stringify(clr.json.phone)}`,
    );
  });
  await it('leaving a nullable field out of a PUT keeps what was stored', async () => {
    // The other half of the same coin, and the half that loses data. If
    // "absent" and `null` collapse together, a PUT that only corrects a
    // last name quietly wipes the phone number and the specialty.
    const withValues = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      phone: '07 98 76 54 32',
      notes: 'Allergique aux arachides',
    });
    status(withValues, 200);
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      last_name: 'Person-Corrected',
    });
    status(r, 200);
    assert(
      r.json.phone === '07 98 76 54 32',
      `the phone number was wiped by an unrelated update, it reads ${JSON.stringify(r.json.phone)}`,
    );
    assert(
      r.json.notes === 'Allergique aux arachides',
      `the notes were wiped by an unrelated update, they read ${JSON.stringify(r.json.notes)}`,
    );
  });
  await it('the audit says when a field was cleared, not just that it is null', async () => {
    // Without this the trail cannot tell the two apart: the row reads null
    // whether the value was just taken away or was never there. A cleared
    // phone number is a deliberate act and should look like one.
    const clr = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, { phone: null });
    status(clr, 200);
    const trail = await call('admin', 'GET', '/api/admin/audit?entity_type=patient&limit=50');
    status(trail, 200);
    const mine = trail.json.filter((e) => e.entity_id === ctx.zzPatient.id);
    assert(mine.length > 0, 'no audit entry for this patient at all');
    const clearEntry = mine.find((e) => (e.detail?.cleared ?? []).includes('phone'));
    assert(
      clearEntry,
      `clearing the phone number left no trace: ${JSON.stringify(mine.slice(0, 3))}`,
    );

    // And the converse: an update that touches nothing nullable must not
    // claim anything was cleared.
    const rename = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      last_name: 'Person-Corrected',
    });
    status(rename, 200);
    const after = await call('admin', 'GET', '/api/admin/audit?entity_type=patient&limit=50');
    status(after, 200);
    const newest = after.json
      .filter((e) => e.entity_id === ctx.zzPatient.id)
      .find((e) => e.at > clearEntry.at);
    assert(newest, 'the rename was not audited');
    assert(
      newest.detail?.cleared === undefined,
      `a rename that cleared nothing reports cleared=${JSON.stringify(newest.detail.cleared)}`,
    );
  });
  await it('a patient with no history deletes cleanly', async () => {
    const c = await call('coord', 'POST', '/api/patients', {
      external_ref: `${Z}-PDEL`,
      first_name: 'Oops',
      last_name: 'Duplicate',
      sex: 'male',
      birth_date: '1990-01-01',
    });
    status(c, 200);
    const r = await call('admin', 'DELETE', `/api/patients/${c.json.id}`);
    status(r, 200);
    const gone = await call('admin', 'GET', `/api/patients/${c.json.id}`);
    status(gone, 404);
  });
  await it('a coordinator cannot delete a patient', async () => {
    const c = await call('coord', 'POST', '/api/patients', {
      external_ref: `${Z}-PNODEL`,
      first_name: 'Still',
      last_name: 'Here',
      sex: 'female',
      birth_date: '1985-05-05',
    });
    status(c, 200);
    const r = await call('coord', 'DELETE', `/api/patients/${c.json.id}`);
    status(r, 403);
  });

  // =====================================================================
  group('stays');
  await it('evaluate a placement without writing', async () => {
    // Sourced from the evaluator, not the availability sort: a free bed in a
    // same-sex room already holding someone of the other sex is free *and*
    // forbidden, and `sex_mismatch` is admin-only, so a coordinator cannot
    // acknowledge past it.
    const { bed, ack } = await admissibleBed(ctx.zzPatient.id, ctx.start, ctx.end);
    ctx.admitBed = bed;
    const r = await call('coord', 'POST', '/api/stays/evaluate', {
      patient_id: ctx.zzPatient.id,
      bed_id: ctx.admitBed.bed_id,
      planned_start: iso(ctx.start),
      planned_end: iso(ctx.end),
    });
    status(r, 200);
    present(r.json.checks, 'checks');
    assert(
      (r.json.forbidden ?? []).length === 0,
      `the evaluator offered a bed it then forbids: ${JSON.stringify(r.json.forbidden)}`,
    );
    ctx.ackCodes = r.json.needs_acknowledgement ?? ack;
  });
  await it('admit to a bed the engine says is free', async () => {
    const r = await call('coord', 'POST', '/api/stays/admit', {
      patient_id: ctx.zzPatient.id,
      bed_id: ctx.admitBed.bed_id,
      planned_start: iso(ctx.start),
      planned_end: iso(ctx.end),
      acknowledge: ctx.ackCodes,
    });
    status(r, 200);
    ctx.stay = r.json.stay_id ?? r.json.id;
    present(ctx.stay, 'stay id');
  });
  await it('admitting the same bed over the same period is refused', async () => {
    const r = await call('coord', 'POST', '/api/stays/admit', {
      patient_id: ctx.patient.id,
      bed_id: ctx.admitBed.bed_id,
      planned_start: iso(ctx.start),
      planned_end: iso(ctx.end),
      acknowledge: [],
    });
    assert(r.status === 409 || r.status === 400, `expected a refusal, got ${r.status}`);
  });
  await it('a viewer cannot admit', async () => {
    const r = await call('viewer', 'POST', '/api/stays/admit', {
      patient_id: ctx.zzPatient.id,
      bed_id: ctx.admitBed.bed_id,
      planned_start: iso(ctx.start),
      planned_end: iso(ctx.end),
    });
    status(r, 403);
  });
  await it('activate the stay', async () => {
    const r = await call('coord', 'POST', `/api/stays/${ctx.stay}/activate`);
    status(r, 200);
  });
  await it('activating twice is refused', async () => {
    const r = await call('coord', 'POST', `/api/stays/${ctx.stay}/activate`);
    status(r, 409);
  });
  await it('the sex cannot change while the patient holds a bed', async () => {
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, { sex: 'male' });
    status(r, 409);
    msgHas(r, 'sexe');
  });
  await it('the birth date cannot change while the patient holds a bed', async () => {
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      birth_date: '1999-01-01',
    });
    status(r, 409);
    msgHas(r, 'naissance');
  });
  await it('re-sending what the server already has stays legal', async () => {
    // The guard is against a *different* value, not against the field being
    // present. Otherwise replaying an export of this very record would fail
    // on its own data.
    const cur = await call('admin', 'GET', `/api/patients/${ctx.zzPatient.id}`);
    status(cur, 200);
    const r = await call('coord', 'PUT', `/api/patients/${ctx.zzPatient.id}`, {
      sex: cur.json.sex,
      birth_date: cur.json.birth_date,
    });
    status(r, 200);
  });
  await it('a bed holding a stay cannot be deleted', async () => {
    const r = await call('admin', 'DELETE', `/api/admin/structure/beds/${ctx.admitBed.bed_id}`);
    status(r, 409);
    msgHas(r, 'séjour');
  });
  await it('a bed holding a stay cannot be switched off', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/beds/${ctx.admitBed.bed_id}`, {
      is_active: false,
    });
    status(r, 409);
  });
  await it('a bed holding a stay can still be renamed', async () => {
    const r = await call('admin', 'PUT', `/api/admin/structure/beds/${ctx.admitBed.bed_id}`, {
      label: `${Z}BedRenamed`,
    });
    status(r, 200);
  });
  await it('a patient who has been admitted cannot be deleted', async () => {
    const r = await call('admin', 'DELETE', `/api/patients/${ctx.zzPatient.id}`);
    status(r, 409);
    msgHas(r, 'historique');
  });

  // =====================================================================
  group('bed requests');
  await it('a demand can carry the room features it needs', async () => {
    const r = await call('coord', 'POST', '/api/requests', {
      patient_id: ctx.zzPatient.id,
      needed_at: iso(ctx.start),
      needed_until: iso(ctx.end),
      required_grade: 1,
      required_attrs: ['accessible', 'quiet'],
      preferred_attrs: { private_bath: 2 },
      preset_code: 'handicap',
      reason: 'needs an accessible room',
    });
    status(r, 200);
    ctx.bedRequest = r.json.id;
    ctx.zzRequired = ['accessible', 'quiet'];
  });
  await it('an unknown room attribute is refused, not silently stored', async () => {
    const r = await call('coord', 'POST', '/api/requests', {
      patient_id: ctx.zzPatient.id,
      needed_at: iso(ctx.start),
      required_attrs: ['teleportation'],
    });
    status(r, 400);
    msgHas(r, 'unknown room attribute');
  });
  await it('the request lists with its specifications', async () => {
    const r = await call('coord', 'GET', '/api/requests');
    status(r, 200);
    const row = (r.json ?? []).find((x) => x.id === ctx.bedRequest);
    present(row, 'the request should be listed');
    assert(
      Array.isArray(row.required_attrs) && row.required_attrs.includes('accessible'),
      `required_attrs not echoed: ${JSON.stringify(row.required_attrs)}`,
    );
    assert(row.preset_code === 'handicap', `preset_code not echoed: ${row.preset_code}`);
  });
  await it('proposals say whether each bed is still free', async () => {
    status(await call('beds', 'POST', `/api/requests/${ctx.bedRequest}/propose`, { limit: 5 }), 200);
    const list = await call('coord', 'GET', '/api/requests');
    const row = (list.json ?? []).find((x) => x.id === ctx.bedRequest);
    present(row, 'request after propose');
    assert(Array.isArray(row.proposals), 'proposals should be an array');
    for (const p of row.proposals) {
      assert(typeof p.available === 'boolean', `proposal lacks available: ${JSON.stringify(p)}`);
      assert(Array.isArray(p.checks), 'proposal lacks checks');
    }
    // Every proposal must satisfy the required features, or the requirement
    // filtered nothing and the list is noise.
    const supply = await call('admin', 'GET', '/api/forecast/supply?attrs=accessible,quiet');
    const allowed = new Set((supply.json.beds ?? []).map((b) => b.bed_id));
    for (const p of row.proposals) {
      assert(
        allowed.has(p.bed_id),
        `proposed bed ${p.bed_label} lacks a required feature`,
      );
    }
    ctx.proposal = row.proposals?.[0]?.id ?? null;
  });
  await it('accepting names the proposal it accepts', async () => {
    if (!ctx.proposal) return;
    status(
      await call('coord', 'POST', `/api/requests/${ctx.bedRequest}/accept`, {
        proposal_id: ctx.proposal,
      }),
      200,
    );
  });
  await it('supply lists beds with their characteristics', async () => {
    const r = await call('viewer', 'GET', '/api/forecast/supply');
    status(r, 200);
    assert(r.json.mode === 'instant', `expected instant mode, got ${r.json.mode}`);
    assert(Array.isArray(r.json.beds), 'beds should be an array');
    if (r.json.beds.length > 0) {
      present(r.json.beds[0].attributes, 'a supply bed should carry its attributes');
      assert(typeof r.json.beds[0].assignable === 'boolean', 'assignable should be a boolean');
    }
  });
  await it('a supply window asks a different question than an instant', async () => {
    const today = new Date().toISOString().slice(0, 10);
    const later = new Date(Date.now() + 2 * 86400000).toISOString().slice(0, 10);
    const r = await call('viewer', 'GET', `/api/forecast/supply?date=${today}&until=${later}`);
    status(r, 200);
    assert(r.json.mode === 'window', `expected window mode, got ${r.json.mode}`);
  });
  await it('the supply filter returns only rooms carrying the attribute', async () => {
    const r = await call('viewer', 'GET', '/api/forecast/supply?attrs=accessible');
    status(r, 200);
    for (const b of r.json.beds) {
      assert(
        b.attributes.accessible === true,
        `bed ${b.bed_label} lacks accessible but was returned`,
      );
    }
  });
  await it('an unknown supply attribute is a 400, not an empty list', async () => {
    const r = await call('viewer', 'GET', '/api/forecast/supply?attrs=teleportation');
    status(r, 400);
    msgHas(r, 'unknown room attribute');
  });

  await it('an empty supply list says which filter is hiding beds', async () => {
    const r = await call('viewer', 'GET', '/api/forecast/supply?attrs=bariatric,quiet');
    status(r, 200);
    present(r.json.near_miss, 'supply should report what the filter hid');
    for (const [attr, n] of Object.entries(r.json.near_miss)) {
      assert(
        ['bariatric', 'quiet'].includes(attr),
        `near_miss names ${attr}, which was never asked for`,
      );
      assert(n > 0, `a zero near-miss should not be reported: ${attr}`);
    }
    // Beds hidden by dropping `bariatric` are beds that have `quiet` and are
    // free. They cannot outnumber the beds a `quiet`-only filter finds free.
    if (r.json.near_miss.bariatric) {
      const one = await call('viewer', 'GET', '/api/forecast/supply?attrs=quiet');
      const free = (one.json.beds ?? []).filter((b) => b.assignable).length;
      assert(
        r.json.near_miss.bariatric <= free,
        `near_miss claims ${r.json.near_miss.bariatric} beds but a quiet-only filter finds ${free}`,
      );
    }
  });

  // The point of the breakdown is that the numbers close. A summary that says
  // "3 pass" over 129 beds has to account for the other 126, or it is a
  // number rather than an explanation.
  await it('the breakdown accounts for every bed it looked at', async () => {
    const r = await call('beds', 'GET', `/api/requests/${ctx.bedRequest}/breakdown`);
    status(r, 200);
    const b = r.json;
    assert(typeof b.evaluated === 'number' && b.evaluated > 0, 'evaluated should be a positive count');
    const excludedTotal = (b.excluded ?? []).reduce((n, g) => n + g.count, 0);
    assert(
      b.evaluated === b.passing + excludedTotal,
      `beds unaccounted: ${b.evaluated} evaluated, ${b.passing} passing, ${excludedTotal} excluded`,
    );
    for (const g of b.excluded ?? []) {
      assert(g.count > 0, `an empty group should not be reported: ${JSON.stringify(g)}`);
      assert(typeof g.code === 'string' && g.code.length > 0, 'an exclusion needs a code');
    }
    ctx.zzBreakdown = b;
  });

  await it('an excluded feature is named, not filed under a category', async () => {
    const b = ctx.zzBreakdown;
    for (const g of (b.excluded ?? []).filter((x) => x.code === 'attribute_missing')) {
      present(g.subject, 'attribute_missing must name the attribute');
      assert(
        g.subject.split(' + ').every((a) => ctx.zzRequired.includes(a)),
        `excluded for ${g.subject}, which was never required: ${JSON.stringify(ctx.zzRequired)}`,
      );
    }
  });

  await it('an unblock entry only offers what was actually asked for', async () => {
    const b = ctx.zzBreakdown;
    for (const u of b.unblock ?? []) {
      assert(u.count > 0, `an empty unblock entry should not be reported: ${JSON.stringify(u)}`);
      assert(u.relax.length > 0, 'an unblock entry must name what to relax');
      for (const item of u.relax) {
        assert(
          item.kind === 'attribute' || item.kind === 'check',
          `unknown relax kind: ${JSON.stringify(item)}`,
        );
        if (item.kind === 'attribute') {
          assert(
            ctx.zzRequired.includes(item.name),
            `offers to relax ${item.name}, which this request never demanded`,
          );
        }
      }
      assert(
        u.is_attributes === u.relax.every((i) => i.kind === 'attribute'),
        `is_attributes disagrees with the items: ${JSON.stringify(u)}`,
      );
    }
  });

  await it('a ranking run reports the same analysis it just computed', async () => {
    const r = await call('beds', 'POST', `/api/requests/${ctx.bedRequest}/propose`, { limit: 5 });
    status(r, 200);
    present(r.json.breakdown, 'propose should report what it excluded');
    assert(
      r.json.breakdown.evaluated === ctx.zzBreakdown.evaluated,
      `the two passes disagree about how many beds exist: ${r.json.breakdown.evaluated} vs ${ctx.zzBreakdown.evaluated}`,
    );
    assert(
      r.json.proposals <= r.json.breakdown.passing,
      `more proposals stored than beds pass: ${r.json.proposals} vs ${r.json.breakdown.passing}`,
    );
  });

  await it("a breakdown of somebody else's request is refused", async () => {
    const r = await call('viewer', 'GET', `/api/requests/${ctx.bedRequest}/breakdown`);
    status(r, 403);
  });

  // =====================================================================
  group('hygiene');
  await it('list turnovers', async () => {
    status(await call('admin', 'GET', '/api/hygiene/turnovers'), 200);
  });
  await it('report a manual cleaning job', async () => {
    const r = await call('admin', 'POST', '/api/hygiene/turnovers', {
      room_id: ctx.occupiedBed.room_id,
      bed_id: ctx.occupiedBed.bed_id,
      kind: 'standard',
      note: 'raised by the CRUD harness',
    });
    status(r, 200);
    present(r.json?.id, 'turnover id');
    ctx.turnover = r.json.id;
    ctx.turnoverView = r.json;
    assert(r.json.state === 'dirty', `a new job should start dirty, got ${r.json.state}`);
  });
  await it('read one turnover back by id', async () => {
    const r = await call('admin', 'GET', `/api/hygiene/turnovers/${ctx.turnover}`);
    status(r, 200);
    assert(r.json.id === ctx.turnover, 'a different turnover came back');
    assert((r.json.checks ?? []).length > 0, 'the detail arrived with no checklist');
    present(r.json.room_label, 'room label on the detail');
    assert(r.json.state === 'dirty', `the detail says ${r.json.state}, the list said dirty`);
  });
  await it('an unknown turnover id is a 404, not an empty object', async () => {
    const r = await call(
      'admin',
      'GET',
      '/api/hygiene/turnovers/00000000-0000-0000-0000-000000000000',
    );
    status(r, 404);
  });
  await it('the checklist comes with the job', async () => {
    assert((ctx.turnoverView.checks ?? []).length > 0, 'the job arrived with no checklist');
    assert(
      ctx.turnoverView.checks.some((c) => c.required),
      'no item on the checklist is marked required',
    );
    ctx.requiredItems = ctx.turnoverView.checks.filter((c) => c.required).map((c) => c.code);
    assert(ctx.turnoverView.outstanding > 0, 'a brand new job should have something outstanding');
  });
  await it('signing off before the checks are done is refused by name', async () => {
    const r = await call('admin', 'POST', `/api/hygiene/turnovers/${ctx.turnover}/cleaned`);
    status(r, 409);
    msgHas(r, 'still outstanding');
  });
  await it('an unknown turnover kind is refused', async () => {
    const r = await call('admin', 'POST', '/api/hygiene/turnovers', {
      room_id: ctx.occupiedBed.room_id,
      kind: 'steam',
    });
    status(r, 400);
    msgHas(r, 'unknown turnover kind');
  });
  await it('inspecting a job nobody declared cleaned is refused', async () => {
    // A ticked checklist is not the same thing as the crew signing off, and a
    // release has to rest on the sign-off rather than on somebody deciding the
    // room looks done. Without this guard a supervisor could hand back a room
    // nobody ever declared finished.
    const made = await call('admin', 'POST', '/api/hygiene/turnovers', {
      room_id: ctx.occupiedBed.room_id,
      bed_id: ctx.occupiedBed.bed_id,
      kind: 'standard',
      note: `${Z} never signed off`,
    });
    status(made, 200);
    const r = await call('admin', 'POST', `/api/hygiene/turnovers/${made.json.id}/inspect`, {
      passed: true,
    });
    status(r, 409);
    msgHas(r, 'only a cleaned job');
    // Give the bed back the way it was found.
    status(await call('admin', 'POST', `/api/hygiene/turnovers/${made.json.id}/abort`), 200);
  });
  await it('start the job', async () => {
    status(await call('admin', 'POST', `/api/hygiene/turnovers/${ctx.turnover}/start`), 200);
  });
  await it('tick every required item', async () => {
    for (const code of ctx.requiredItems) {
      const r = await call('admin', 'POST', `/api/hygiene/turnovers/${ctx.turnover}/check`, {
        item_code: code,
        checked: true,
      });
      status(r, 200);
    }
  });
  await it('mark cleaned once nothing is outstanding', async () => {
    const r = await call('admin', 'POST', `/api/hygiene/turnovers/${ctx.turnover}/cleaned`);
    status(r, 200);
  });
  await it('inspection releases the room', async () => {
    const r = await call('admin', 'POST', `/api/hygiene/turnovers/${ctx.turnover}/inspect`, {
      passed: true,
    });
    status(r, 200);
    const freed = r.json?.released_beds ?? [];
    assert(
      freed.includes(ctx.occupiedBed.bed_id),
      `the release did not report freeing the bed the lock was laid on: ${JSON.stringify(freed)}`,
    );

    const blocks = await call('admin', 'GET', '/api/blocks?state=all');
    status(blocks, 200);
    const rows = Array.isArray(blocks.json) ? blocks.json : (blocks.json?.blocks ?? []);
    const left = rows.filter(
      (b) => b.bed_id === ctx.occupiedBed.bed_id && b.kind === 'cleaning',
    );
    assert(left.length === 0, `a released job left ${left.length} cleaning lock(s) on the bed`);

    // The released bucket is new. It is the throughput half of the board, and
    // a job that released today has to be visible in it today.
    const board = await call('admin', 'GET', '/api/hygiene/board');
    status(board, 200);
    const unit = (board.json ?? []).find((u) => u.unit_id === ctx.turnoverView.unit_id);
    present(unit, 'the unit the job belongs to is missing from the board');
    assert(unit.released > 0, `a job released today is not counted: ${JSON.stringify(unit)}`);
  });

  // The bug this repair exists for. `awaiting_inspection` was read off a state
  // nothing ever wrote, so the one number a cleaning supervisor watches sat at
  // zero forever, and a ward full of cleaned-but-unsigned rooms looked
  // identical to an empty one. A job parked in `cleaned` still has its lock
  // on and nobody has signed for it: that is precisely what awaiting
  // inspection means, and it has to count.
  await it('a cleaned job counts as awaiting inspection', async () => {
    const made = await call('admin', 'POST', '/api/hygiene/turnovers', {
      room_id: ctx.occupiedBed.room_id,
      bed_id: ctx.occupiedBed.bed_id,
      kind: 'standard',
      note: `${Z} parked for inspection`,
    });
    status(made, 200);
    const id = made.json.id;
    for (const code of (made.json.checks ?? []).filter((c) => c.required).map((c) => c.code)) {
      status(
        await call('admin', 'POST', `/api/hygiene/turnovers/${id}/check`, {
          item_code: code,
          checked: true,
        }),
        200,
      );
    }
    status(await call('admin', 'POST', `/api/hygiene/turnovers/${id}/cleaned`), 200);

    const board = await call('admin', 'GET', '/api/hygiene/board');
    status(board, 200);
    const unit = (board.json ?? []).find((u) => u.unit_id === made.json.unit_id);
    present(unit, 'the unit the parked job belongs to is missing from the board');
    assert(
      unit.awaiting_inspection > 0,
      `a cleaned job is not counted as awaiting inspection: ${JSON.stringify(unit)}`,
    );

    // Clear it again so the overlap test below starts from a known zero.
    status(await call('admin', 'POST', `/api/hygiene/turnovers/${id}/inspect`, { passed: true }), 200);
  });

  // Two jobs on one bed. Releasing one must not free the other's lock. The
  // old code lifted by kind — every cleaning lock on the bed — so finishing
  // one room's clean handed back a bed another job was still holding, and a
  // bed that somebody believes is free is worse than a bed that is not.
  await it('releasing one job leaves another sharing the bed locked', async () => {
    const a = await call('admin', 'POST', '/api/hygiene/turnovers', {
      room_id: ctx.occupiedBed.room_id,
      bed_id: ctx.occupiedBed.bed_id,
      kind: 'standard',
      note: `${Z} overlap A`,
    });
    status(a, 200);
    const b = await call('admin', 'POST', '/api/hygiene/turnovers', {
      room_id: ctx.occupiedBed.room_id,
      bed_id: ctx.occupiedBed.bed_id,
      kind: 'terminal',
      note: `${Z} overlap B`,
    });
    status(b, 200);

    for (const view of [a.json, b.json]) {
      for (const code of (view.checks ?? []).filter((c) => c.required).map((c) => c.code)) {
        status(
          await call('admin', 'POST', `/api/hygiene/turnovers/${view.id}/check`, {
            item_code: code,
            checked: true,
          }),
          200,
        );
      }
      status(await call('admin', 'POST', `/api/hygiene/turnovers/${view.id}/cleaned`), 200);
    }

    const locks = async () => {
      const r = await call('admin', 'GET', '/api/blocks?state=all');
      status(r, 200);
      const rows = Array.isArray(r.json) ? r.json : (r.json?.blocks ?? []);
      return rows.filter((k) => k.bed_id === ctx.occupiedBed.bed_id && k.kind === 'cleaning');
    };

    assert((await locks()).length === 2, 'two jobs on one bed should hold two locks');

    status(
      await call('admin', 'POST', `/api/hygiene/turnovers/${a.json.id}/inspect`, { passed: true }),
      200,
    );
    assert(
      (await locks()).length === 1,
      'releasing one of two jobs unlocked the other one too',
    );

    status(
      await call('admin', 'POST', `/api/hygiene/turnovers/${b.json.id}/inspect`, { passed: true }),
      200,
    );
    assert((await locks()).length === 0, 'releasing the last job should clear the bed');
  });

  await it('a released job cannot be aborted', async () => {
    // A released job carries an inspector's signature. Relabelling it aborted
    // would erase the record of a bed being cleared.
    const r = await call('admin', 'POST', `/api/hygiene/turnovers/${ctx.turnover}/abort`);
    status(r, 409);
    msgHas(r, 'already finished');
  });

  // =====================================================================
  group('materiel');
  await it('create an asset', async () => {
    const r = await call('tech', 'POST', '/api/materiel/assets', {
      kind: 'fridge',
      label: `${Z} Fridge`,
      unit_id: ctx.unit.id,
    });
    status(r, 200);
    ctx.asset = r.json.id;
  });
  await it('an asset with no label is refused', async () => {
    const r = await call('tech', 'POST', '/api/materiel/assets', { kind: 'fridge', label: '  ' });
    status(r, 400);
    msgHas(r, 'needs a label');
  });
  await it('an unknown asset status is refused', async () => {
    const r = await call('tech', 'PATCH', `/api/materiel/assets/${ctx.asset}`, { status: 'exploded' });
    status(r, 400);
    msgHas(r, 'unknown asset status');
  });
  await it('a work order needs a title', async () => {
    const r = await call('tech', 'POST', '/api/materiel/workorders', { title: '' });
    status(r, 400);
    msgHas(r, 'needs a title');
  });
  await it('raise a work order for an asset that is not installed in a bed', async () => {
    // Regression: this answered 500 for every fridge, TV and wheelchair in
    // the house. The handler read the asset's nullable bed_id as a
    // non-Option and the decode blew up before the insert could commit.
    const r = await call('tech', 'POST', '/api/materiel/workorders', {
      title: `${Z} order`,
      kind: 'corrective',
      priority: 'high',
      asset_id: ctx.asset,
    });
    status(r, 200);
    ctx.order = r.json.id;
    assert(r.json.bed_id == null, 'a fridge should not come back attached to a bed');
    present(r.json.unit_id, 'the order should still know which unit it belongs to');
  });
  await it('record an inspection against an asset with no bed', async () => {
    // Same decode trap in the inspection path: the COALESCE that resolves the
    // asset's unit is allowed to come back empty, and that should be a
    // refusal about the location, not a 500.
    const r = await call('tech', 'POST', '/api/materiel/inspections', {
      asset_id: ctx.asset,
      passed: true,
      note: 'routine',
    });
    assert(
      r.status === 200 || (r.status === 400 && !String(r.msg).includes('decoding')),
      `expected a clean answer, got ${r.status} — ${r.msg}`,
    );
  });
  await it('an unknown order kind is refused', async () => {
    const r = await call('tech', 'POST', '/api/materiel/workorders', {
      title: 'x',
      kind: 'haunted',
    });
    status(r, 400);
  });
  await it('close the order', async () => {
    const r = await call('tech', 'POST', `/api/materiel/workorders/${ctx.order}/status`, {
      status: 'done',
    });
    status(r, 200);
    assert(r.json.previous !== undefined, 'expected the previous status back');
  });
  await it('an unknown order status is refused', async () => {
    const r = await call('tech', 'POST', `/api/materiel/workorders/${ctx.order}/status`, {
      status: 'wobbled',
    });
    status(r, 400);
  });
  await it('a maintenance plan needs a positive interval', async () => {
    const r = await call('tech', 'POST', '/api/materiel/plans', {
      title: `${Z} plan`,
      asset_kind: 'fridge',
      interval_days: 0,
    });
    status(r, 400);
    msgHas(r, 'at least one day');
  });

  // =====================================================================
  group('repas');
  await it('create a menu', async () => {
    const r = await call('catering', 'POST', '/api/repas/menus', {
      date: day(1),
      meal: 'lunch',
      unit_id: ctx.unit.id,
      title: `${Z} Lunch`,
    });
    status(r, 200);
  });
  await it('an unknown meal is refused', async () => {
    const r = await call('catering', 'POST', '/api/repas/menus', {
      date: day(1),
      meal: 'brunch',
      unit_id: ctx.unit.id,
      title: 'x',
    });
    status(r, 400);
    msgHas(r, 'unknown meal');
  });
  await it('an RFC-3339 date is refused where a bare date is required', async () => {
    const r = await call('catering', 'POST', '/api/repas/menus', {
      date: iso(Date.now()),
      meal: 'lunch',
      unit_id: ctx.unit.id,
      title: 'x',
    });
    status(r, 400);
  });
  await it('order a tray', async () => {
    const r = await call('catering', 'POST', '/api/repas/orders', {
      stay_id: ctx.stay,
      date: day(1),
      meal: 'lunch',
    });
    if (r.status === 200) ctx.mealOrder = r.json.id;
  });
  await it('the kitchen board answers', async () => {
    status(await call('catering', 'GET', `/api/repas/kitchen?date=${day(1)}`), 200);
  });

  // The regime an order carries has to be on the menu of the unit that order
  // belongs to. The bulk box used to offer the union of every selected ward's
  // regimes, which let one batch write a regime onto a ward that does not
  // serve it; and the single order bound `menu_id` straight from the request,
  // so a client could pin an order to any menu in the hospital. Both paths now
  // resolve against the unit's own menu, through one shared helper.
  const tight = { date: day(2), meal: 'dinner', unit_id: ctx.unit.id };
  await it('a menu carrying only standard is published for the guard tests', async () => {
    const r = await call('catering', 'POST', '/api/repas/menus', {
      ...tight,
      title: `${Z} Standard only`,
      options: [{ code: 'standard', label: 'Standard' }],
    });
    status(r, 200);
  });
  await it('the regime that IS on the menu is accepted', async () => {
    const r = await call('catering', 'POST', '/api/repas/orders', {
      stay_id: ctx.stay,
      date: tight.date,
      meal: tight.meal,
      option_code: 'standard',
    });
    status(r, 200);
  });
  await it('a single order for a regime the unit does not serve is refused', async () => {
    const r = await call('catering', 'POST', '/api/repas/orders', {
      stay_id: ctx.stay,
      date: tight.date,
      meal: tight.meal,
      option_code: 'diabetic',
    });
    status(r, 409);
    assert(
      r.json.code === 'menu_option_unavailable',
      `expected a stable code, got ${JSON.stringify(r.json)}`,
    );
  });
  await it('a client-supplied menu_id no longer decides anything', async () => {
    // A uuid that is no menu at all. It used to go straight into the insert;
    // the server resolves its own now, so the order simply lands.
    const r = await call('catering', 'POST', '/api/repas/orders', {
      stay_id: ctx.stay,
      date: tight.date,
      meal: tight.meal,
      menu_id: '00000000-0000-4000-8000-000000000000',
      option_code: 'standard',
    });
    status(r, 200);
  });
  await it('bulk rejects a stay whose ward does not serve the regime', async () => {
    const r = await call('catering', 'POST', '/api/repas/orders/bulk', {
      stay_ids: [ctx.stay],
      date: tight.date,
      meal: tight.meal,
      action: 'set',
      option_code: 'diabetic',
    });
    status(r, 200);
    assert(r.json.rejected >= 1, `expected a rejection, got ${JSON.stringify(r.json)}`);
    assert(r.json.done === 0, 'a rejected stay must not also count as done');
    assert((r.json.rejected_reasons || []).length >= 1, 'the rejection must carry a reason');
  });
  await it('souper is seeded, so the 19:00 screen is not empty', async () => {
    const r = await call('catering', 'GET', `/api/repas/menus?date=${day(1)}&meal=supper`);
    status(r, 200);
    const rows = Array.isArray(r.json) ? r.json : (r.json?.menus ?? []);
    assert(rows.length > 0, 'no supper menus were seeded — the evening screen opens dead');
  });

  // =====================================================================
  group('transports');
  await it('create a vehicle', async () => {
    const r = await call('admin', 'POST', '/api/transports/vehicles', {
      label: `${Z} Van`,
      kind: 'van',
      seats: 4,
    });
    status(r, 200);
    ctx.vehicle = r.json.id;
  });
  await it('a vehicle with no seats is refused', async () => {
    const r = await call('admin', 'POST', '/api/transports/vehicles', { label: 'x', seats: 0 });
    status(r, 400);
    msgHas(r, 'at least one seat');
  });
  await it('create a transport request', async () => {
    const r = await call('crew', 'POST', '/api/transports/requests', {
      patient_id: ctx.zzPatient.id,
      scheduled_at: iso(Date.now() + 7200000),
      kind: 'internal',
    });
    status(r, 200);
    ctx.transport = r.json.id;
  });
  await it('an unknown transport kind is refused', async () => {
    const r = await call('crew', 'POST', '/api/transports/requests', {
      patient_id: ctx.zzPatient.id,
      scheduled_at: iso(Date.now() + 7200000),
      kind: 'teleport',
    });
    status(r, 400);
    msgHas(r, 'unknown transport kind');
  });
  await it('assign the vehicle', async () => {
    const r = await call('crew', 'POST', `/api/transports/requests/${ctx.transport}/assign`, {
      vehicle_id: ctx.vehicle,
    });
    status(r, 200);
  });
  await it('the board answers', async () => {
    status(await call('crew', 'GET', '/api/transports/board'), 200);
  });

  // =====================================================================
  group('services');
  await it('create a catalogue item', async () => {
    const r = await call('svc', 'POST', '/api/services/catalog', {
      code: `${Z}svc`,
      label: `${Z} Barber`,
      category: 'grooming',
      provider: 'external',
    });
    status(r, 200);
    ctx.serviceItem = r.json.id;
  });
  await it('an unknown category is refused', async () => {
    const r = await call('svc', 'POST', '/api/services/catalog', {
      code: `${Z}bad`,
      label: 'x',
      category: 'sorcery',
    });
    status(r, 400);
    msgHas(r, 'unknown service category');
  });
  await it('book a service', async () => {
    const r = await call('svc', 'POST', '/api/services/bookings', {
      item_id: ctx.serviceItem,
      patient_id: ctx.zzPatient.id,
      scheduled_at: iso(Date.now() + 86400000),
    });
    status(r, 200);
  });
  await it('create a provider', async () => {
    const r = await call('svc', 'POST', '/api/services/providers', {
      name: `${Z} Provider`,
      kind: 'external',
    });
    status(r, 200);
    ctx.provider = r.json.id;
  });
  await it('a provider hour with an end before its start is refused', async () => {
    const r = await call('svc', 'POST', `/api/services/providers/${ctx.provider}/hours`, {
      day_of_week: 2,
      starts: '16:00',
      ends: '09:00',
      max_appts: 4,
    });
    status(r, 400);
  });
  await it('a provider day outside the week is refused', async () => {
    const r = await call('svc', 'POST', `/api/services/providers/${ctx.provider}/hours`, {
      day_of_week: 9,
      starts: '09:00',
      ends: '16:00',
      max_appts: 4,
    });
    status(r, 400);
  });
  await it('the weekly planning answers', async () => {
    const r = await call('svc', 'GET', '/api/services/planning?days=7');
    status(r, 200);
    present(r.json.providers, 'providers');
  });
  await it('a multi-day series reports per-day skip reasons rather than failing', async () => {
    const r = await call('svc', 'POST', '/api/services/bookings/bulk', {
      item_id: ctx.serviceItem,
      patient_id: ctx.zzPatient.id,
      from: day(1),
      to: day(5),
      time: '10:00',
    });
    status(r, 200);
    assert(Array.isArray(r.json.skipped), 'expected a skipped[] array');
  });

  // =====================================================================
  group('visites');
  await it('register a visit', async () => {
    const r = await call('reception', 'POST', '/api/visites/visits', {
      patient_id: ctx.patient.id,
      visitor_name: `${Z} Visitor`,
      party_size: 2,
    });
    status(r, 200);
    ctx.visit = r.json.id;
  });
  await it('a visit with no visitor name is refused', async () => {
    const r = await call('reception', 'POST', '/api/visites/visits', {
      patient_id: ctx.patient.id,
      visitor_name: '  ',
    });
    status(r, 400);
    msgHas(r, 'needs a visitor name');
  });
  await it('a party of zero is refused', async () => {
    const r = await call('reception', 'POST', '/api/visites/visits', {
      patient_id: ctx.patient.id,
      visitor_name: 'x',
      party_size: 0,
    });
    status(r, 400);
  });
  await it('arrival issues a badge', async () => {
    const r = await call('reception', 'POST', `/api/visites/visits/${ctx.visit}/arrive`, {
      override_hours: true,
    });
    status(r, 200);
    present(r.json.badge_code, 'badge code');
  });
  await it('arriving twice is refused', async () => {
    const r = await call('reception', 'POST', `/api/visites/visits/${ctx.visit}/arrive`, {
      override_hours: true,
    });
    status(r, 409);
  });
  await it('depart', async () => {
    status(await call('reception', 'POST', `/api/visites/visits/${ctx.visit}/depart`), 200);
  });
  await it('the lobby answers', async () => {
    status(await call('reception', 'GET', '/api/visites/lobby'), 200);
  });

  // =====================================================================
  // The five non-medical modules were built on `modules::require` alone, and
  // three of their handlers skipped even that. These pin the closures: a photo
  // is not a public file, a delete answers truthfully about the row it was
  // pointed at, and a nullable column can actually be emptied.
  group('module guards');

  // A real PNG, built here. `uploads::store` runs the bytes through the
  // image crate, so a hand-written base64 with a correct signature and an
  // invented IDAT is rejected at the codec and the guard under test never
  // gets exercised.
  function pngBytes(w = 8, h = 8) {
    const sig = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(w, 0);
    ihdr.writeUInt32BE(h, 4);
    ihdr[8] = 8; // bit depth
    ihdr[9] = 2; // truecolour RGB
    const stride = w * 3 + 1;
    const raw = Buffer.alloc(h * stride);
    for (let y = 0; y < h; y++) {
      raw[y * stride] = 0; // filter: none
      for (let x = 0; x < w; x++) {
        const o = y * stride + 1 + x * 3;
        raw[o] = (x * 40) % 256;
        raw[o + 1] = (y * 40) % 256;
        raw[o + 2] = 128;
      }
    }
    const chunk = (type, data) => {
      const len = Buffer.alloc(4);
      len.writeUInt32BE(data.length, 0);
      const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
      const crc = Buffer.alloc(4);
      crc.writeUInt32BE(crc32(body) >>> 0, 0);
      return Buffer.concat([len, body, crc]);
    };
    return Buffer.concat([
      sig,
      chunk('IHDR', ihdr),
      chunk('IDAT', deflateSync(raw)),
      chunk('IEND', Buffer.alloc(0)),
    ]);
  }
  async function uploadPhoto(orderId) {
    const fd = new FormData();
    fd.append('photos', new Blob([pngBytes()], { type: 'image/png' }), 'evidence.png');
    const res = await fetch(`${BASE}/api/materiel/workorders/${orderId}/photos`, {
      method: 'POST',
      headers: { authorization: `Bearer ${await login('tech')}` },
      body: fd,
    });
    const text = await res.text();
    let json = null;
    try {
      json = JSON.parse(text);
    } catch {
      /* not the envelope */
    }
    return { status: res.status, json, msg: json?.message ?? text };
  }

  await it('upload a photo to a work order', async () => {
    const ord = await call('tech', 'POST', '/api/materiel/workorders', {
      title: `${Z} photo evidence`,
      kind: 'corrective',
      priority: 'medium',
      unit_id: ctx.unit.id,
    });
    status(ord, 200);
    const r = await uploadPhoto(ord.json.id);
    status(r, 200);
    assert(Array.isArray(r.json) && r.json.length === 1, `expected one stored photo, got ${r.text}`);
    ctx.storedPhoto = r.json[0].stored_name;
    present(ctx.storedPhoto, 'stored name');
  });

  await it('the module owner reads the photo back', async () => {
    const res = await fetch(`${BASE}/api/materiel/photos/${ctx.storedPhoto}`, {
      headers: { authorization: `Bearer ${await login('tech')}` },
    });
    assert(res.status === 200, `expected 200 for the technician who uploaded it, got ${res.status}`);
  });

  await it('a user without the materiel grant cannot read the photo', async () => {
    // This is the hole. The handler took `_user: AuthUser` and went straight
    // to the disk, so a cook — or any logged-in account with no materiel
    // grant at all — could pull a photo off a maintenance order by name.
    for (const who of ['catering', 'viewer', 'reception']) {
      const res = await fetch(`${BASE}/api/materiel/photos/${ctx.storedPhoto}`, {
        headers: { authorization: `Bearer ${await login(who)}` },
      });
      assert(
        res.status === 403,
        `expected ${who} to be refused the photo, got ${res.status}`,
      );
      await res.text();
    }
  });

  await it('a stored name with no row behind it is a 404, not a disk read', async () => {
    // The name is resolved in the database before anything touches the
    // uploads directory, so the directory is not somewhere a logged-in user
    // can walk by guessing at filenames.
    const res = await fetch(`${BASE}/api/materiel/photos/00000000-dead-beef-0000-000000000000.jpg`, {
      headers: { authorization: `Bearer ${await login('tech')}` },
    });
    assert(res.status === 404, `expected 404 for a name with no row, got ${res.status}`);
    await res.text();
  });

  await it('PATCH clears a serial with null and keeps it when the field is absent', async () => {
    const mk = await call('tech', 'POST', '/api/materiel/assets', {
      kind: 'tv',
      label: `${Z} TV`,
      serial: 'SN-KEEP-1',
      notes: 'panel scratched',
      unit_id: ctx.unit.id,
    });
    status(mk, 200);
    const id = mk.json.id;

    // Absent must mean keep, or a rename would wipe the serial.
    const renamed = await call('tech', 'PATCH', `/api/materiel/assets/${id}`, { label: `${Z} TV b2` });
    status(renamed, 200);
    assert(
      renamed.json.serial === 'SN-KEEP-1',
      `an omitted serial should have been kept, got ${JSON.stringify(renamed.json.serial)}`,
    );
    assert(
      renamed.json.notes === 'panel scratched',
      `an omitted note should have been kept, got ${JSON.stringify(renamed.json.notes)}`,
    );

    // null must mean clear, or a worn-off label leaves the old number on the
    // register forever.
    const cleared = await call('tech', 'PATCH', `/api/materiel/assets/${id}`, {
      serial: null,
      notes: null,
    });
    status(cleared, 200);
    assert(
      cleared.json.serial === null,
      `serial:null should clear it, got ${JSON.stringify(cleared.json.serial)}`,
    );
    assert(
      cleared.json.notes === null,
      `notes:null should clear it, got ${JSON.stringify(cleared.json.notes)}`,
    );
  });

  await it('PATCH clears the bed slot with null', async () => {
    // The cockpit's bed row carries its uuid as `bed_id`, not `id` — the
    // same key every other test here uses.
    const bedId = ctx.occupiedBed.bed_id;
    const mk = await call('tech', 'POST', '/api/materiel/assets', {
      kind: 'mattress',
      label: `${Z} Mattress`,
      bed_id: bedId,
    });
    status(mk, 200);
    const id = mk.json.id;
    assert(mk.json.bed_id === bedId, 'the mattress should start in the bed');

    const r = await call('tech', 'PATCH', `/api/materiel/assets/${id}`, { bed_id: null });
    status(r, 200);
    assert(r.json.bed_id === null, `bed_id:null should free the slot, got ${JSON.stringify(r.json.bed_id)}`);
  });

  // A syntactically valid UUID that nothing hands out, for the "row is not
  // there" cases.
  const nowhere = () => '00000000-0000-4000-8000-000000000000';
  // set_hours answers {ok:true} without the id, so the row is found the way
  // a screen would find it.
  async function findHoursId(unitId, dow) {
    const r = await call('reception', 'GET', '/api/visites/hours');
    const rows = Array.isArray(r.json) ? r.json : [];
    return rows.find((h) => h.unit_id === unitId && h.day_of_week === dow)?.id ?? null;
  }

  await it('delete_hours on an id that never existed is a 404, not ok', async () => {
    // It used to answer {ok:true} against a row that was not there, which
    // tells the front desk the hours are gone when the likelier story is
    // that they never were.
    const r = await call('reception', 'DELETE', `/api/visites/hours/${nowhere()}`);
    status(r, 404);
  });

  await it('delete_hours removes a row that is really there', async () => {
    const mk = await call('reception', 'POST', '/api/visites/hours', {
      unit_id: ctx.unit.id,
      day_of_week: 3,
      starts: '14:00',
      ends: '18:00',
      max_visitors: 2,
    });
    status(mk, 200);
    const id = mk.json.id ?? (await findHoursId(ctx.unit.id, 3));
    present(id, 'the hours row id');

    const del = await call('reception', 'DELETE', `/api/visites/hours/${id}`);
    status(del, 200);
    assert(del.json.ok === true, 'the delete should report ok');

    const again = await call('reception', 'DELETE', `/api/visites/hours/${id}`);
    status(again, 404);
  });

  await it('a menu retires, and republishing brings it back', async () => {
    const key = { date: day(3), meal: 'lunch', unit_id: ctx.unit.id };
    const mk = await call('catering', 'POST', '/api/repas/menus', {
      ...key,
      title: `${Z} Retirement Menu`,
      options: ['standard'],
    });
    status(mk, 200);
    const id = mk.json.id;

    const off = await call('catering', 'POST', `/api/repas/menus/${id}/toggle`, {});
    status(off, 200);
    assert(off.json.is_active === false, `toggle should retire it, got ${JSON.stringify(off.json)}`);

    const listed = await call(
      'catering',
      'GET',
      `/api/repas/menus?date=${key.date}&unit=${key.unit_id}&meal=${key.meal}`,
    );
    status(listed, 200);
    const rows = Array.isArray(listed.json) ? listed.json : [];
    assert(
      !rows.some((m) => m.id === id),
      'a retired menu should not appear in the list',
    );

    // ...but it has to be findable. Without this the retire button is a
    // one-way door: the card vanishes, and restoring it would require knowing
    // the id of something no screen shows any more.
    const withRetired = await call(
      'catering',
      'GET',
      `/api/repas/menus?date=${key.date}&unit=${key.unit_id}&meal=${key.meal}&include_retired=true`,
    );
    status(withRetired, 200);
    const retiredRow = (Array.isArray(withRetired.json) ? withRetired.json : []).find(
      (m) => m.id === id,
    );
    present(retiredRow, 'the retired menu should still be listable with include_retired');
    assert(
      retiredRow.is_active === false,
      `the view should carry is_active:false, got ${JSON.stringify(retiredRow.is_active)}`,
    );

    const back_on = await call('catering', 'POST', `/api/repas/menus/${id}/toggle`, {});
    status(back_on, 200);
    assert(back_on.json.is_active === true, 'the toggle should bring it back');

    // The trap this is really testing: the upsert used to leave is_active
    // alone, so republishing a retired menu wrote a menu that stayed
    // invisible and there was no screen explaining why.
    const republished = await call('catering', 'POST', '/api/repas/menus', {
      ...key,
      title: `${Z} Retirement Menu v2`,
      options: ['standard', 'vegetarian'],
    });
    status(republished, 200);
    const after = await call(
      'catering',
      'GET',
      `/api/repas/menus?date=${key.date}&unit=${key.unit_id}&meal=${key.meal}`,
    );
    status(after, 200);
    const back = (Array.isArray(after.json) ? after.json : []).find((m) => m.id === id);
    present(back, 'the republished menu should be visible again');
  });

  await it('toggling a menu that is not there is a 404', async () => {
    const r = await call('catering', 'POST', `/api/repas/menus/${nowhere()}/toggle`, {});
    status(r, 404);
  });

  await it('a vehicle carrying live runs cannot be retired', async () => {
    // ctx.vehicle was assigned a scheduled run in the transports group.
    const r = await call('admin', 'POST', `/api/transports/vehicles/${ctx.vehicle}/toggle`, {});
    status(r, 409);
    msgHas(r, 'planifiée');
  });

  await it('a vehicle with nothing on it retires, and comes back', async () => {
    const mk = await call('admin', 'POST', '/api/transports/vehicles', {
      label: `${Z} Spare Van`,
      kind: 'van',
      seats: 2,
    });
    status(mk, 200);
    const id = mk.json.id;

    const off = await call('admin', 'POST', `/api/transports/vehicles/${id}/toggle`, {});
    status(off, 200);
    assert(off.json.is_active === false, `expected retired, got ${JSON.stringify(off.json)}`);

    // And the guard that was already there still holds: a retired vehicle
    // cannot be assigned.
    const asg = await call('crew', 'POST', `/api/transports/requests/${ctx.transport}/assign`, {
      vehicle_id: id,
    });
    status(asg, 409);

    const on = await call('admin', 'POST', `/api/transports/vehicles/${id}/toggle`, {});
    status(on, 200);
    assert(on.json.is_active === true, 'expected it back in service');
  });

  await it('toggling a vehicle or plan that is not there is a 404', async () => {
    status(await call('admin', 'POST', `/api/transports/vehicles/${nowhere()}/toggle`, {}), 404);
    status(await call('tech', 'POST', `/api/materiel/plans/${nowhere()}/toggle`, {}), 404);
  });

  // =====================================================================
  group('settings');
  await it('branding is readable without being logged in', async () => {
    const res = await fetch(`${BASE}/api/branding`);
    status({ status: res.status }, 200);
  });
  await it('a branding update bumps the version', async () => {
    const before = (await call('admin', 'GET', '/api/admin/settings/branding')).json?.version ?? 0;
    const r = await call('admin', 'PUT', '/api/admin/settings/branding', { name_override: `${Z} Hospital` });
    status(r, 200);
    assert((r.json.version ?? 0) > before, `version did not advance (${before} -> ${r.json?.version})`);
  });
  await it('a logo that is not an image data URL is refused', async () => {
    const r = await call('admin', 'PUT', '/api/admin/settings/branding', { logo: 'http://x/y.png' });
    status(r, 400);
    msgHas(r, 'inline image data URL');
  });
  await it('the effective policy resolves all five knobs', async () => {
    const r = await call('admin', 'PUT', '/api/admin/policy/global', { cleaning_minutes: 60 });
    status(r, 200);
    present(r.json.cleaning_minutes, 'cleaning_minutes');
  });
  await it('a non-admin cannot write the policy', async () => {
    const r = await call('coord', 'PUT', '/api/admin/policy/global', { cleaning_minutes: 1 });
    status(r, 403);
  });

  // =====================================================================
  group('admin: bands, compatibility, users');
  await it('bands list', async () => {
    status(await call('admin', 'GET', '/api/admin/bands'), 200);
  });
  await it('validate reports a broken ladder without throwing', async () => {
    const r = await call('admin', 'POST', '/api/admin/bands/validate', {
      candidate: { code: 'zz', min_age: 200, max_age: 10, color: '#888', icon: 'x' },
    });
    status(r, 200);
    assert(r.json.valid === false, 'a 200-to-10 range should not validate');
  });
  await it('a user with a short password is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/users', {
      username: `${Z}user`,
      display_name: 'Z',
      password: 'short',
      role: 'viewer',
    });
    status(r, 400);
    msgHas(r, 'at least 10 characters');
  });
  await it('an unknown role is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/users', {
      username: `${Z}user`,
      display_name: 'Z',
      password: 'longenough123',
      role: 'supreme',
    });
    status(r, 400);
    msgHas(r, 'unknown role');
  });
  await it('create a user', async () => {
    const r = await call('admin', 'POST', '/api/admin/users', {
      username: `${Z}user`,
      display_name: `${Z} User`,
      password: 'longenough123',
      role: 'viewer',
    });
    status(r, 200);
  });
  await it('a duplicate username is refused', async () => {
    const r = await call('admin', 'POST', '/api/admin/users', {
      username: `${Z}user`,
      display_name: 'dup',
      password: 'longenough123',
      role: 'viewer',
    });
    status(r, 409);
  });
  await it('a compatibility verdict must be one of three words', async () => {
    const r = await call('admin', 'PUT', '/api/admin/compatibility', {
      existing_tag: 'dementia',
      incoming_tag: 'infectious',
      verdict: 'maybe',
    });
    status(r, 400);
    msgHas(r, 'ok, warn or block');
  });

  // =====================================================================
  // Last, because a discharge lays a cleaning job and the tray order above
  // wants a live stay. The lifecycle is tested in the order it happens.
  group('stays: sortie');
  await it('discharge the stay', async () => {
    const r = await call('coord', 'POST', `/api/stays/${ctx.stay}/discharge`, {
      cleaning_minutes: 0,
      reason: 'closed by the CRUD harness',
    });
    status(r, 200);
  });
  await it('discharging twice is refused', async () => {
    const r = await call('coord', 'POST', `/api/stays/${ctx.stay}/discharge`, {
      cleaning_minutes: 0,
    });
    status(r, 409);
    msgHas(r, 'only an active stay');
  });

  // =====================================================================
  // Plan blanc. Last, because it moves real beds into real rooms and the
  // assertions want to watch what the lift does to them.
  group('plan blanc');

  /**
   * Put a stay into a specific bed, whatever the matcher says.
   *
   * The held-bed case needs a patient actually in a surge bed, and a surge
   * bed is a bed that did not exist an hour ago in a room that was not
   * described as holding it — so whether it admits anyone is a matter of
   * grade and sex policy, not of anything this case is about. Admin can
   * acknowledge everything, and trying patients until one lands keeps the
   * case testing the lift rather than the matcher.
   */
  async function admitIntoBed(bedId) {
    const patients = await call('admin', 'GET', '/api/patients?limit=200');
    status(patients, 200);
    const list = patients.json?.patients ?? patients.json ?? [];
    const tried = [];
    for (const p of list) {
      if (p.current_bed) continue;
      const ev = await call('admin', 'POST', '/api/stays/evaluate', {
        patient_id: p.id,
        bed_id: bedId,
        planned_start: iso(ctx.start),
        planned_end: iso(ctx.end),
      });
      if (ev.status !== 200) continue;
      const forbidden = ev.json.forbidden ?? [];
      const ack = ev.json.needs_acknowledgement ?? [];
      if (forbidden.length > 0) {
        tried.push(`${p.last_name}:${forbidden.join('/')}`);
        continue;
      }
      const admit = await call('admin', 'POST', '/api/stays/admit', {
        patient_id: p.id,
        bed_id: bedId,
        planned_start: iso(ctx.start),
        planned_end: iso(ctx.end),
        grade_required: 0,
        acknowledge: ack,
        reason: 'plan blanc harness',
      });
      if (admit.status === 200) return { stay: admit.json.stay_id, patient: p.id };
      tried.push(`${p.last_name}:admit ${admit.status}`);
    }
    throw new Error(`no patient would admit into the surge bed - tried ${tried.length}`);
  }

  await it('a plan blanc with no stated reason is refused', async () => {
    const r = await call('crisis', 'POST', '/api/plan-blanc/activate', { reason: '   ' });
    status(r, 400);
  });

  await it('a non-manager grant cannot trigger the surge', async () => {
    const r = await call('recall', 'POST', '/api/plan-blanc/activate', { reason: 'essai de rappel' });
    status(r, 403);
    msgHas(r, 'crisis_manager');
    msgHas(r, 'recall_worker');
  });

  await it('a room with no headroom is refused rather than silently converted', async () => {
    const sup = await call('crisis', 'GET', '/api/plan-blanc/supply');
    status(sup, 200);
    const room = (sup.json.rooms ?? []).find((x) => x.headroom === 0 && x.convertible > 0);
    present(room, 'a room with no headroom but convertible capacity');
    const r = await call('crisis', 'POST', '/api/plan-blanc/activate', {
      reason: `${Z} conversion non autorisee`,
      open: { rooms: [{ room_id: room.room_id, beds: 1, convert: false }] },
    });
    status(r, 200);
    assert((r.json.report.opened ?? []).length === 0, 'nothing should have opened without convert');
    assert(
      (r.json.report.refused ?? []).some((x) => x.includes('convert')),
      `the refusal should name convert, got ${JSON.stringify(r.json.report.refused)}`,
    );
    // Clean the empty activation back up so the next case can start one.
    const cur = await call('crisis', 'GET', '/api/plan-blanc/current');
    status(cur, 200);
    const lift = await call('crisis', 'POST', `/api/plan-blanc/${cur.json.id}/lift`, {
      reason: 'nettoyage',
    });
    status(lift, 200);
  });

  await it('converting opens beds and records the previous capacity', async () => {
    const sup = await call('crisis', 'GET', '/api/plan-blanc/supply');
    status(sup, 200);
    const room = (sup.json.rooms ?? []).find((x) => x.convertible >= 2);
    present(room, 'a convertible room');
    const r = await call('crisis', 'POST', '/api/plan-blanc/activate', {
      reason: `${Z} afflux`,
      open: { rooms: [{ room_id: room.room_id, beds: 2, convert: true }] },
    });
    status(r, 200);
    ctx.pbActivation = r.json.activation.id;
    ctx.pbRoom = room;
    assert(r.json.report.opened.length === 2, `expected 2 beds opened, got ${r.json.report.opened.length}`);
    assert(r.json.report.expanded.length === 1, 'the expansion should be recorded');
    assert(
      r.json.report.expanded[0].previous_capacity === room.capacity,
      'the recorded previous capacity must be the value the room had',
    );
    assert(r.json.report.expanded[0].raised_to === room.capacity + 2, 'raised_to should be +2');
  });

  await it('a second concurrent activation is refused by name', async () => {
    const r = await call('crisis', 'POST', '/api/plan-blanc/activate', { reason: `${Z} second` });
    status(r, 409);
    assert(
      r.json?.code === 'activation_already_open',
      `expected code activation_already_open, got ${JSON.stringify(r.json)}`,
    );
  });

  await it('the surge beds are real beds and show on the cockpit', async () => {
    const beds = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    status(beds, 200);
    assert(beds.json.length === 2, 'two surge beds should be recorded');
    const ids = beds.json.map((b) => b.bed_id);
    const cock = await call('crisis', 'GET', '/api/cockpit');
    status(cock, 200);
    const seen = JSON.stringify(cock.json);
    for (const id of ids) assert(seen.includes(id), `surge bed ${id} is not on the cockpit`);
  });

  await it('a non-manager can work the phone list and read the surge', async () => {
    const rec = await call('recall', 'POST', `/api/plan-blanc/${ctx.pbActivation}/recalls`, {
      full_name: 'Test Personne',
      role_label: 'IDE',
    });
    status(rec, 200);
    const patch = await call('recall', 'PATCH', `/api/plan-blanc/${ctx.pbActivation}/recalls/${rec.json.id}`, {
      status: 'acknowledged',
      expected_at: iso(ctx.start),
    });
    status(patch, 200);
    assert(patch.json.acknowledged_at !== null, 'acknowledging should stamp the time itself');
    const jr = await call('recall', 'POST', `/api/plan-blanc/${ctx.pbActivation}/journal`, {
      text: 'note du standard',
    });
    status(jr, 200);
    const cap = await call('recall', 'GET', `/api/plan-blanc/${ctx.pbActivation}/capacity`);
    status(cap, 200);
  });

  await it('a non-manager cannot declare a target or close a bed', async () => {
    const t = await call('recall', 'POST', `/api/plan-blanc/${ctx.pbActivation}/targets`, {
      unit_id: ctx.pbRoom.unit_id,
      free_beds: 2,
    });
    status(t, 403);
    const beds = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    const c = await call('recall', 'POST', `/api/plan-blanc/${ctx.pbActivation}/beds/${beds.json[0].bed_id}/close`, {});
    status(c, 403);
  });

  await it('a bed carrying a stay at lift time is held, not forced', async () => {
    const beds = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    status(beds, 200);
    const held = await admitIntoBed(beds.json[0].bed_id);
    ctx.pbHeldBed = beds.json[0];
    ctx.pbHeldStay = held.stay;
    const lift = await call('crisis', 'POST', `/api/plan-blanc/${ctx.pbActivation}/lift`, {
      reason: `${Z} fin`,
    });
    status(lift, 200);
    ctx.pbLift = lift.json;
    assert(lift.json.held === 1, `expected 1 held bed, got ${lift.json.held}`);
    assert(
      lift.json.removed === 1,
      `the other bed had no history and should be removed, got ${lift.json.removed}`,
    );
    assert(
      lift.json.held_detail.some((x) => x.includes(ctx.pbHeldBed.bed_label)),
      'the held bed should be named in the report',
    );
  });

  await it('the capacity restore is refused and named when rows exceed the previous value', async () => {
    const rep = ctx.pbLift;
    present(rep, 'the lift report');
    assert(
      rep.capacity_restored === 0,
      `nothing should be restored while the room still holds a bed above its old ceiling, got ${rep.capacity_restored}`,
    );
    assert(
      rep.capacity_blocked.some((x) => x.includes(ctx.pbRoom.room_label)),
      `the blocked room should be named, got ${JSON.stringify(rep.capacity_blocked)}`,
    );
  });

  await it('a held bed is reported standing rather than silently closed', async () => {
    const beds = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    status(beds, 200);
    const row = beds.json.find((b) => b.bed_id === ctx.pbHeldBed.bed_id);
    present(row, 'the held bed row');
    assert(row.closed_as === 'held', `the lift should have marked it held, got ${row.closed_as}`);
    assert(row.is_active === true, 'a held bed is still standing and still assigned');
  });

  await it('closing a held bed before the patient has gone is refused', async () => {
    const r = await call(
      'crisis',
      'POST',
      `/api/plan-blanc/${ctx.pbActivation}/beds/${ctx.pbHeldBed.bed_id}/close`,
      {},
    );
    status(r, 409);
    msgHas(r, 'still carries a stay');
  });

  await it('a bed closed after its stay ends is retired, not deleted', async () => {
    // A planned stay cannot be discharged directly, so it is activated first.
    const act = await call('admin', 'POST', `/api/stays/${ctx.pbHeldStay}/activate`, {});
    status(act, 200);
    const dis = await call('admin', 'POST', `/api/stays/${ctx.pbHeldStay}/discharge`, {
      cleaning_minutes: 0,
      reason: 'plan blanc harness',
    });
    status(dis, 200);

    const r = await call(
      'crisis',
      'POST',
      `/api/plan-blanc/${ctx.pbActivation}/beds/${ctx.pbHeldBed.bed_id}/close`,
      {},
    );
    status(r, 200);
    assert(r.json.closed_as === 'retired', `expected retired, got ${r.json.closed_as}`);

    const beds = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    const row = beds.json.find((b) => b.bed_id === ctx.pbHeldBed.bed_id);
    assert(row.is_active === false, 'a retired bed is deactivated, not deleted');
    assert(row.state === 'out-of-service', `expected out-of-service, got ${row.state}`);
  });

  await it('lifting the same activation twice is refused', async () => {
    const r = await call('crisis', 'POST', `/api/plan-blanc/${ctx.pbActivation}/lift`, {
      reason: 'encore',
    });
    status(r, 409);
    assert(r.json?.code === 'activation_not_active', `expected activation_not_active, got ${JSON.stringify(r.json)}`);
  });

  await it('a new activation is allowed once the previous one is lifted', async () => {
    const cur = await call('crisis', 'GET', '/api/plan-blanc/current');
    status(cur, 200);
    assert(cur.json === null, 'no activation should be running after the lift');
    const r = await call('crisis', 'POST', '/api/plan-blanc/activate', { reason: `${Z} deuxieme` });
    status(r, 200);
    ctx.pbSecond = r.json.activation.id;
  });

  await it('a lift closes only the beds its own activation opened', async () => {
    const first = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    status(first, 200);
    const before = first.json.find((b) => b.bed_id === ctx.pbHeldBed.bed_id);
    present(before, 'the first activation still owns its bed');

    const second = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbSecond}/beds`);
    status(second, 200);
    assert(second.json.length === 0, 'the second activation opened no beds');

    const lift = await call('crisis', 'POST', `/api/plan-blanc/${ctx.pbSecond}/lift`, {
      reason: `${Z} fin deuxieme`,
    });
    status(lift, 200);
    for (const k of ['removed', 'retired', 'restored', 'held']) {
      assert(lift.json[k] === 0, `the second lift should have touched no ${k}, got ${lift.json[k]}`);
    }

    // The invariant is that nothing changed, whatever the previous case left
    // behind. Comparing the row to itself rather than to a remembered value
    // means this case cannot be broken by a case that legitimately moved it.
    const after = await call('crisis', 'GET', `/api/plan-blanc/${ctx.pbActivation}/beds`);
    const row = after.json.find((b) => b.bed_id === ctx.pbHeldBed.bed_id);
    present(row, 'the first activation still lists its bed');
    assert(
      row.closed_as === before.closed_as && row.is_active === before.is_active,
      `the second lift must not touch another activation's bed: was ${before.closed_as}/${before.is_active}, now ${row.closed_as}/${row.is_active}`,
    );
    assert(first.json.length === 2, 'the first activation still lists two beds');
  });

  await it('a granted non-manager still cannot lift the new activation', async () => {
    const r = await call('recall', 'POST', `/api/plan-blanc/${ctx.pbSecond}/lift`, { reason: 'x' });
    status(r, 403);
  });

  report();
}

function report() {
  const byGroup = new Map();
  for (const r of results) {
    if (!byGroup.has(r.g)) byGroup.set(r.g, []);
    byGroup.get(r.g).push(r);
  }
  let pass = 0;
  let fail = 0;
  let gaps = 0;
  console.log('\nCRUD test plan — every module, create / read / update / delete and the refusals\n');
  console.log(`target: ${BASE}\n`);
  for (const [g, rows] of byGroup) {
    console.log(`  ${g}`);
    for (const r of rows) {
      if (r.ok === true) {
        pass += 1;
        console.log(`    PASS  ${r.n}`);
      } else if (r.ok === null) {
        gaps += 1;
        console.log(`    GAP   ${r.n} — ${r.err}`);
      } else {
        fail += 1;
        console.log(`    FAIL  ${r.n} — ${r.err}`);
      }
    }
  }
  console.log(`\n  ${pass} passed   ${fail} failed   ${gaps} not exposed by the API\n`);
  process.exit(fail > 0 ? 1 : 0);
}

main().catch((e) => {
  console.error('harness blew up:', e);
  process.exit(2);
});
