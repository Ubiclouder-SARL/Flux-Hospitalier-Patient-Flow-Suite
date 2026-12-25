/**
 * Import harness for the reference registries and patients.
 *
 * Companion to crud-test.mjs, and run the same way: against a throwaway
 * seeded database, never the demo. Import writes, and an import that lands
 * where it should not is harder to undo than a bad click because it can be
 * fifty rows of it.
 *
 *   docker exec pm-dev-db psql -U pm -d postgres \
 *     -c "DROP DATABASE IF EXISTS pm_import_test;" -c "CREATE DATABASE pm_import_test OWNER pm;"
 *   docker run --rm -v pm-cargo-target:/target pm-builder \
 *     /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
 *     --database-url postgres://pm:pm-dev@host.docker.internal:5433/pm_import_test \
 *     seed --demo --force
 *   docker run -d --name pm-import-test -p 8447:8447 -v pm-cargo-target:/target pm-builder \
 *     /target/x86_64-unknown-linux-gnu/debug/flux-hospitalier \
 *     --database-url postgres://pm:pm-dev@host.docker.internal:5433/pm_import_test \
 *     --bind 0.0.0.0:8447 serve --no-migrate --http
 *   node scripts/import-test.mjs
 *
 * What this is really checking is not that a row can be written. It is the
 * three things that make an import safe rather than frightening: a dry run
 * writes nothing, a bad row stops the whole file, and a column the file
 * does not mention does not silently reset what is already there.
 *
 * Rows are looked up by their reported line number rather than by position
 * in the array. The first data row is line 2, and indexing by position is
 * how a test ends up asserting against the wrong row and reporting a
 * passing suite over a broken import.
 */

const BASE = process.env.PM_BASE_URL || 'http://127.0.0.1:8447';

let pass = 0;
let fail = 0;

function check(name, cond, detail = '') {
  if (cond) {
    pass++;
    console.log(`  PASS  ${name}`);
  } else {
    fail++;
    console.log(`  FAIL  ${name}${detail ? '   <- ' + detail : ''}`);
  }
}

async function login(user, password) {
  const res = await fetch(`${BASE}/api/auth/login`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ username: user, password }),
  });
  if (!res.ok) throw new Error(`login ${user}: ${res.status}`);
  return (await res.json()).token;
}

async function imp(tok, dataset, csv, dry = true) {
  const res = await fetch(`${BASE}/api/import/${dataset}?dry_run=${dry}`, {
    method: 'POST',
    headers: { authorization: `Bearer ${tok}`, 'content-type': 'text/csv' },
    body: csv,
  });
  const text = await res.text();
  return { status: res.status, body: res.ok ? JSON.parse(text) : null, err: res.ok ? null : text };
}

async function exportCsv(tok, dataset) {
  const res = await fetch(`${BASE}/api/export/${dataset}`, {
    headers: { authorization: `Bearer ${tok}` },
  });
  return res.ok ? (await res.text()).replace(/\r\n/g, '\n') : null;
}

/** Report rows keyed by the line they belong to. */
function byLine(body) {
  return Object.fromEntries((body?.rows ?? []).map((r) => [r.line, r]));
}

function lineOf(csv, n) {
  return (csv.split('\n')[n - 1] ?? '').trim();
}

const admin = await login('demo-admin', 'admin-libre-2026');
const coord = await login('car-coord', 'coordinator-libre-2026');

// The suite asserts `created` counts, which only mean anything on a
// database that has not seen these rows before. A second run against the
// same database would report every fixture as an update and look like a
// regression. Recreate the throwaway database rather than editing the
// numbers.
{
  const leftovers = [];
  for (const ds of ['block_reasons', 'room_types', 'specialties', 'patients']) {
    const csv = await exportCsv(admin, ds);
    if (csv && /(^|\n)zz_/.test(csv)) leftovers.push(ds);
  }
  if (leftovers.length) {
    console.log(`\nThis suite needs a fresh database: leftover zz_* fixtures in ${leftovers.join(', ')}.`);
    console.log('See the header of this file for the three commands that build one.\n');
    process.exit(2);
  }
}

// ---------------------------------------------------------------------------
console.log('\n--- who may import ---');
{
  const r = await imp(coord, 'block_reasons', 'code,label_fr\nzz_no,Nope\n', true);
  check('a coordinator cannot import at all', r.status === 403, `got ${r.status}`);
}

// ---------------------------------------------------------------------------
console.log('\n--- a dry run is a dry run ---');
{
  const before = await exportCsv(admin, 'block_reasons');
  const r = await imp(admin, 'block_reasons', 'code,label_fr,color,sort_order,active\nzz_dry,Raison seche,#ff0000,90,yes\n', true);
  check('dry run answers 200 with a report', r.status === 200 && r.body?.rows?.length === 1, `status=${r.status}`);
  check('dry run says it would create', byLine(r.body)[2]?.action === 'created', JSON.stringify(byLine(r.body)[2]));
  check('dry run reports applied=false', r.body?.applied === false, `applied=${r.body?.applied}`);
  check('dry run reports no id, because there is none yet', byLine(r.body)[2]?.id == null, JSON.stringify(byLine(r.body)[2]));
  const after = await exportCsv(admin, 'block_reasons');
  check('nothing reached the database', before === after, 'the dry run wrote something');
}

// ---------------------------------------------------------------------------
console.log('\n--- one bad row stops the whole file ---');
{
  const csv = [
    'code,label_fr,color,sort_order,active',
    'zz_good1,Ligne valide,#111111,80,yes',
    'BAD CODE,Mauvais code,#222222,81,yes',
    'zz_good2,Ligne valide deux,#333333,82,yes',
  ].join('\n');
  const r = await imp(admin, 'block_reasons', csv, false);
  const rows = byLine(r.body);
  check('a write with a bad row applies nothing', r.status === 200 && r.body?.applied === false,
    `applied=${r.body?.applied} status=${r.status}`);
  check('the bad line is named and explained', rows[3]?.ok === false && String(rows[3]?.errors?.[0]).includes('BAD CODE'),
    JSON.stringify(rows[3]));
  check('a good row says why it was not written', String(rows[2]?.errors?.[0]).includes('not written'),
    JSON.stringify(rows[2]));
  check('the count of rejected rows is right', r.body?.rejected === 1, `rejected=${r.body?.rejected}`);
  const after = await exportCsv(admin, 'block_reasons');
  check('neither good row landed either', !after.includes('zz_good1') && !after.includes('zz_good2'),
    'a partial registry landed');
}

// ---------------------------------------------------------------------------
console.log('\n--- a clean file lands, and re-imports as updates ---');
{
  const csv = [
    'code,label_fr,color,sort_order,active',
    'zz_alpha,Alpha,#123456,91,yes',
    'zz_beta,Beta,#654321,92,no',
  ].join('\n');
  const r = await imp(admin, 'block_reasons', csv, false);
  check('clean write applied', r.body?.applied === true, JSON.stringify({ s: r.status, e: r.err }));
  check('two created', r.body?.created === 2, `created=${r.body?.created}`);
  check('a real id is reported on a write', typeof byLine(r.body)[2]?.id === 'string' && byLine(r.body)[2].id.length === 36,
    JSON.stringify(byLine(r.body)[2]));

  const after = await exportCsv(admin, 'block_reasons');
  check('zz_alpha is in the table', after.includes('zz_alpha'));
  const beta = after.split('\n').find((l) => l.startsWith('zz_beta')) ?? '';
  check('active=no round-tripped', beta.includes(',no'), beta);

  const again = await imp(admin, 'block_reasons', csv, false);
  check('re-import updates instead of duplicating', again.body?.updated === 2 && again.body?.created === 0,
    `created=${again.body?.created} updated=${again.body?.updated}`);
  const count = (await exportCsv(admin, 'block_reasons')).split('\n').filter((l) => l.startsWith('zz_alpha')).length;
  check('still exactly one zz_alpha row', count === 1, `${count} rows`);
}

// ---------------------------------------------------------------------------
console.log('\n--- a column the file omits does not reset the row ---');
{
  // zz_alpha was created with #123456 and sort 91.
  const csv = 'code,label_fr\nzz_alpha,Alpha renomme\n';
  const r = await imp(admin, 'block_reasons', csv, false);
  check('the no-column import applied', r.body?.applied === true, JSON.stringify(r.body?.rows));
  const row = (await exportCsv(admin, 'block_reasons')).split('\n').find((l) => l.startsWith('zz_alpha')) ?? '';
  check('color kept, not reset to the column default', row.includes('#123456'), row);
  check('sort_order kept', row.includes(',91,'), row);
  check('the label that was supplied did change', row.includes('Alpha renomme'), row);
}

// ---------------------------------------------------------------------------
console.log('\n--- the same key twice in one file ---');
{
  const csv = 'code,label_fr\nzz_dup,First\nzz_dup,Second\n';
  const r = await imp(admin, 'block_reasons', csv, true);
  const rows = byLine(r.body);
  check('the second occurrence is rejected', rows[3]?.ok === false, JSON.stringify(rows[3]));
  check('the error points back at the first line', String(rows[3]?.errors?.[0]).includes('line 2'),
    JSON.stringify(rows[3]?.errors));
}

// ---------------------------------------------------------------------------
console.log('\n--- patients ---');
{
  const csv = [
    'reference,first_name,last_name,sex,birth_date,mobility_level,specialty,phone',
    'ZZ-P1,Claire,Dubois,F,1954-03-12,wheelchair,cardio,0102030405',
    'ZZ-P2,Marc,Dupont,homme,15/07/1980,autonomous,chir,',
    'ZZ-P3,Mauvais,Sexe,X,1990-01-01,autonomous,cardio,',
    'ZZ-P4,Sans,Date,male,,autonomous,cardio,',
    'ZZ-P5,Specialte,Inconnue,male,1990-01-01,autonomous,NOPE,',
    'ZZ-P6,Mobilite,Valide,male,1990-01-01,flying,cardio,',
    'ZZ-P7,Ne,Demain,male,2099-01-01,autonomous,cardio,',
  ].join('\n');
  const r = await imp(admin, 'patients', csv, true);
  const rows = byLine(r.body);
  check('F normalises to female', rows[2]?.ok === true, JSON.stringify(rows[2]));
  check('JJ/MM/AAAA parses and `homme` is accepted', rows[3]?.ok === true, JSON.stringify(rows[3]));
  check('an unknown sex is rejected', rows[4]?.ok === false, JSON.stringify(rows[4]));
  check('a missing birth_date is rejected', rows[5]?.ok === false, JSON.stringify(rows[5]));
  check('an unknown specialty is rejected', rows[6]?.ok === false, JSON.stringify(rows[6]));
  check('an unknown mobility level is rejected', rows[7]?.ok === false, JSON.stringify(rows[7]));
  check('a future birth_date is rejected', rows[8]?.ok === false, JSON.stringify(rows[8]));
  check('five rejected, two clean', r.body?.rejected === 5 && r.body?.total === 7,
    `rejected=${r.body?.rejected} total=${r.body?.total}`);

  const good = csv.split('\n').slice(0, 3).join('\n');
  const w = await imp(admin, 'patients', good, false);
  check('the two clean patients are written', w.body?.applied === true && w.body?.created === 2,
    JSON.stringify({ a: w.body?.applied, c: w.body?.created, e: w.err }));
  const back = await exportCsv(admin, 'patients');
  const p1 = back.split('\n').find((l) => l.startsWith('ZZ-P1')) ?? '';
  check('the patient round-trips as female', p1.split(',')[3] === 'female', p1);
  check('the specialty resolved to cardio', p1.includes('cardio'), p1);
}

// ---------------------------------------------------------------------------
console.log('\n--- a patient in a bed keeps their sex and birth date ---');
{
  const stays = (await exportCsv(admin, 'stays')).split('\n').filter((l) => l.split(',')[5] === 'active');
  if (!stays.length) {
    console.log('  SKIP  no active stay in the seeded world');
  } else {
    const ref = stays[0].split(',')[0];
    const bad = `reference,first_name,last_name,sex,birth_date\n${ref},Change,Name,female,1960-01-01\n`;
    const r = await imp(admin, 'patients', bad, true);
    const rows = byLine(r.body);
    check('changing sex or birth_date on an occupied patient is refused', rows[2]?.ok === false,
      JSON.stringify(rows[2]));
    check('the reason names the stay in progress',
      String(rows[2]?.errors?.[0]).includes('stay is in progress'), JSON.stringify(rows[2]?.errors));

    const nameOnly = `reference,first_name,last_name\n${ref},Juste,LeNom\n`;
    const ok = await imp(admin, 'patients', nameOnly, true);
    check('a name-only change on the same patient is allowed', byLine(ok.body)[2]?.ok === true,
      JSON.stringify(byLine(ok.body)[2]));
  }
}

// ---------------------------------------------------------------------------
console.log('\n--- the catalogue resolves a provider by name ---');
{
  const known = (await exportCsv(admin, 'providers')).split('\n').slice(1)
    .map((l) => l.split(',')[0]).filter(Boolean);
  if (!known.length) {
    console.log('  SKIP  no seeded providers to reference');
  } else {
    const real = known[0];
    const csv = [
      'code,label,category,provider,duration_min,active',
      'zz_cut1,Coupe interne,grooming,internal,20,yes',
      `zz_cut2,Coupe externe,grooming,${real},30,yes`,
      'zz_cut3,Fantome,grooming,Who Is That,30,yes',
      'zz_cut4,Categorie Floue,mystery,internal,30,yes',
    ].join('\n');
    const r = await imp(admin, 'service_catalog', csv, true);
    const rows = byLine(r.body);
    check('a literal `internal` needs no provider', rows[2]?.ok === true, JSON.stringify(rows[2]));
    check(`a real provider name resolves (${real})`, rows[3]?.ok === true, JSON.stringify(rows[3]));
    check('an unknown provider is rejected rather than invented', rows[4]?.ok === false,
      JSON.stringify(rows[4]));
    check('an unknown category is rejected', rows[5]?.ok === false, JSON.stringify(rows[5]));
  }
}

// ---------------------------------------------------------------------------
console.log('\n--- malformed input ---');
{
  check('a header with no rows is rejected', (await imp(admin, 'block_reasons', 'code,label_fr\n', true)).status === 400);
  check('an empty body is rejected', (await imp(admin, 'block_reasons', '', true)).status === 400);
  const bad = await imp(admin, 'stays', 'a,b\n1,2\n', true);
  check('an operational dataset cannot be imported',
    bad.status === 400 && String(bad.err).includes('cannot import'),
    `${bad.status} ${String(bad.err).slice(0, 90)}`);
  const badColor = await imp(admin, 'room_types', 'code,color\nzz_t,not-a-colour\n', true);
  check('a malformed colour is caught before the database sees it',
    byLine(badColor.body)[2]?.ok === false, JSON.stringify(byLine(badColor.body)[2]));
  const badBeds = await imp(admin, 'room_types', 'code,min_beds,max_beds\nzz_t,4,2\n', true);
  check('max_beds below min_beds is rejected by name',
    String(byLine(badBeds.body)[2]?.errors?.[0]).includes('max_beds'),
    JSON.stringify(byLine(badBeds.body)[2]));
}

// ---------------------------------------------------------------------------
console.log('\n--- a file from a French Excel ---');
{
  const bom = '\uFEFFcode,label_fr\nzz_bom,Bom test\n';
  const r = await imp(admin, 'block_reasons', bom, true);
  check('a leading byte-order mark does not break the header', byLine(r.body)[2]?.ok === true,
    JSON.stringify(r.body?.rows));
  check('the BOM did not leak into the code', byLine(r.body)[2]?.action === 'created',
    JSON.stringify(byLine(r.body)[2]));
}

// ---------------------------------------------------------------------------
console.log('\n--- the export is a valid import file ---');
{
  // Round-tripping the export through the import is the whole point of the
  // pair: if the file the server writes cannot be read back by the server,
  // the loop is broken and someone will discover that at 6am.
  for (const ds of ['block_reasons', 'room_types', 'specialties', 'patients']) {
    const csv = await exportCsv(admin, ds);
    const r = await imp(admin, ds, csv, true);
    const rejected = r.body?.rejected ?? -1;
    check(`${ds} exports to a file that imports clean`, r.status === 200 && rejected === 0,
      `status=${r.status} rejected=${rejected} ${JSON.stringify(r.body?.rows?.find((x) => !x.ok))}`);
  }
}

console.log(`\n${pass} passed, ${fail} failed\n`);
process.exit(fail ? 1 : 0);
