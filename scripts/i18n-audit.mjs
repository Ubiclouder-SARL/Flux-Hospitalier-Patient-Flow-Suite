#!/usr/bin/env node
/**
 * i18n coverage gate.
 *
 * A browser sweep only proves the states it happened to reach. A dialog
 * behind a button nobody clicked, an error string that only fires on a
 * conflict, a wall slide that appears twice a day — those can carry a raw
 * key for months and nobody sees it, because seeing it requires living in
 * that state.
 *
 * This walks every translation call in the source and asserts the key
 * exists in all three locales. It is strictly stronger than a UI sweep for
 * coverage, and it costs two seconds.
 *
 *   node scripts/i18n-audit.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const ROOT = path.resolve(import.meta.dirname, '..');
const SRC = path.join(ROOT, 'apps/ui/src');
const I18N = path.join(SRC, 'i18n.ts');
const LOCALES = ['fr', 'en', 'de'];

const require = createRequire(path.join(ROOT, 'apps/ui/package.json'));
const esbuild = require('esbuild');

/**
 * Pull the three resource trees out of i18n.ts.
 *
 * The file also wires up i18next, which needs the real i18next and a DOM to
 * initialise. Stripping the imports and the init call leaves the plain data
 * objects, which is all we want, and it means there is exactly one copy of
 * the truth — we read the same file the app reads rather than a mirror that
 * could drift.
 */
function loadLocales() {
  const src = fs.readFileSync(I18N, 'utf8');
  const data = src
    .replace(/\nvoid i18n\.use[\s\S]*$/, '\n')
    .replace(/^import[\s\S]*?from\s+['"][^'"]*['"];?\s*$/gm, '')
    .concat('\nexport { fr, en, de };\n');
  const out = esbuild.transformSync(data, { loader: 'ts', format: 'cjs' });
  const mod = { exports: {} };
  new Function('module', 'exports', out.code)(mod, mod.exports);
  const missing = LOCALES.filter((l) => !mod.exports[l]);
  if (missing.length) throw new Error(`i18n.ts does not export: ${missing.join(', ')}`);
  return Object.fromEntries(LOCALES.map((l) => [l, mod.exports[l].translation]));
}

function walk(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(p, acc);
    else if (/\.tsx?$/.test(entry.name) && p !== I18N) acc.push(p);
  }
  return acc;
}

/**
 * Every translation call, with the literal that names the key.
 *
 * `t(` is matched only where it starts a call rather than sitting inside an
 * identifier, so `start(` and `fmt(` do not register.
 */
const CALL = /(?:^|[^\w$.])(?:i18n\.)?t\(\s*(['"`])((?:\\.|(?!\1)[^\\])*)\1/g;

function resolveKey(tree, key) {
  let node = tree;
  for (const part of key.split('.')) {
    if (node === null || typeof node !== 'object' || !(part in node)) return false;
    node = node[part];
  }
  return true;
}

function isObject(tree, key) {
  let node = tree;
  for (const part of key.split('.')) {
    if (node === null || typeof node !== 'object' || !(part in node)) return false;
    node = node[part];
  }
  return node !== null && typeof node === 'object';
}

const locales = loadLocales();
const files = walk(SRC);
const missing = [];
const unchecked = [];
let checked = 0;

for (const file of files) {
  const src = fs.readFileSync(file, 'utf8');
  const lines = src.split('\n');
  let m;
  CALL.lastIndex = 0;
  while ((m = CALL.exec(src)) !== null) {
    const [, quote, raw] = m;
    const lineNo = src.slice(0, m.index).split('\n').length;
    const where = `${path.relative(ROOT, file)}:${lineNo}`;

    if (quote === '`' && raw.includes('${')) {
      // A template key can only be checked as far as its static prefix. The
      // prefix has to be a real branch; beyond that we cannot know the key
      // without running the app, so it is listed rather than asserted.
      const prefix = raw.slice(0, raw.indexOf('${')).replace(/\.$/, '');
      if (!prefix) {
        unchecked.push({ where, key: raw, why: 'no static prefix at all' });
        continue;
      }
      const bad = LOCALES.filter((l) => !isObject(locales[l], prefix));
      if (bad.length) {
        missing.push({ where, key: prefix + '.…', locales: bad, kind: 'dynamic prefix' });
      }
      continue;
    }

    const key = raw.replace(/\\(['"`])/g, '$1');
    checked += 1;
    const bad = LOCALES.filter((l) => !resolveKey(locales[l], key));
    if (bad.length) missing.push({ where, key, locales: bad, kind: 'static' });
  }
}

/**
 * The backend hands the front end translation keys.
 *
 * A placement rule names itself as `rules.<code>`, the module registry
 * names its nav items `nav.<name>` and its label `module.<id>`, and the UI
 * renders whatever string arrives. If nobody translated it, the raw key
 * shows up at the worst possible moment — a dialog telling a nurse why she
 * cannot admit a patient. Nothing in the front-end source references those
 * strings, so a front-end-only audit cannot see them.
 *
 * Only the three namespaces that are genuinely translation keys are
 * checked. Other dotted literals in the Rust (event topics, file names like
 * `ca.pem`) are identifiers and are left alone.
 */
const BACKEND_NS = ['nav', 'rules', 'module'];
const RUST_CALL = /"((?:nav|rules|module)\.[a-z0-9_]+(?:\.[a-z0-9_]+)*)"/g;

function rustFiles(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    if (entry.isDirectory()) rustFiles(p, acc);
    else if (/\.rs$/.test(entry.name)) acc.push(p);
  }
  return acc;
}

let backendKeys = 0;
const cratesDir = path.join(ROOT, 'crates');
if (fs.existsSync(cratesDir)) {
  for (const file of rustFiles(cratesDir)) {
    const src = fs.readFileSync(file, 'utf8');
    RUST_CALL.lastIndex = 0;
    let m;
    while ((m = RUST_CALL.exec(src)) !== null) {
      const key = m[1];
      const lineNo = src.slice(0, m.index).split('\n').length;
      const where = `${path.relative(ROOT, file)}:${lineNo}`;
      backendKeys += 1;
      const bad = LOCALES.filter((l) => !resolveKey(locales[l], key));
      if (bad.length) missing.push({ where, key, locales: bad, kind: 'emitted by backend' });
    }
  }
}

console.log(
  `i18n audit — ${files.length} front-end files, ${checked} static keys, ${backendKeys} backend-emitted keys`,
);

if (unchecked.length) {
  console.log(`\n${unchecked.length} call(s) with no checkable prefix:`);
  for (const u of unchecked) console.log(`  ${u.where}  ${u.key}  (${u.why})`);
}

if (missing.length) {
  console.error(`\n${missing.length} missing key(s):`);
  for (const x of missing) {
    console.error(`  ${x.where}`);
    console.error(`      ${x.kind} "${x.key}" absent from: ${x.locales.join(', ')}`);
  }
  process.exitCode = 1;
} else {
  console.log('\nEvery translation call resolves in fr, en and de.');
}
