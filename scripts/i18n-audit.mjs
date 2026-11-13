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
 * exists in every locale found under `apps/ui/src/locales/`. It is strictly
 * stronger than a UI sweep for coverage, and it costs two seconds.
 *
 *   node scripts/i18n-audit.mjs
 */
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const ROOT = path.resolve(import.meta.dirname, '..');
const SRC = path.join(ROOT, 'apps/ui/src');
const I18N = path.join(SRC, 'i18n.ts');
const LOCALE_DIR = path.join(SRC, 'locales');

/**
 * Locales are discovered from `src/locales/*.ts` rather than hardcoded.
 *
 * A gate that has to be told about a new language is a gate that quietly
 * stops checking the languages nobody remembered to add.
 */
const LOCALES = fs
  .readdirSync(LOCALE_DIR)
  .filter((f) => /^[a-z]{2}(-[A-Za-z]{2})?\.ts$/.test(f))
  .map((f) => f.replace(/\.ts$/, ''))
  .sort();
if (!LOCALES.length) throw new Error(`no locale files found in ${path.relative(ROOT, LOCALE_DIR)}`);

const require = createRequire(path.join(ROOT, 'apps/ui/package.json'));
const esbuild = require('esbuild');

/**
 * Pull the resource tree out of each locale file.
 *
 * The locale files are plain data modules that default-export
 * `{ translation: {...} }`, so esbuild turns them into something we can
 * evaluate directly. We read the same files the app reads rather than a
 * mirror that could drift.
 */
function loadLocales() {
  const out = {};
  for (const code of LOCALES) {
    const file = path.join(LOCALE_DIR, `${code}.ts`);
    const built = esbuild.transformSync(fs.readFileSync(file, 'utf8'), {
      loader: 'ts',
      format: 'cjs',
    });
    const mod = { exports: {} };
    new Function('module', 'exports', built.code)(mod, mod.exports);
    const tree = mod.exports.default;
    if (!tree || typeof tree.translation !== 'object') {
      throw new Error(
        `${path.relative(ROOT, file)} must default-export an object with a \`translation\` namespace`,
      );
    }
    out[code] = tree.translation;
  }
  return out;
}

function walk(dir, acc = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, entry.name);
    // The locale files are the data being checked against, not call sites.
    if (entry.isDirectory()) {
      if (p !== LOCALE_DIR) walk(p, acc);
    } else if (/\.tsx?$/.test(entry.name) && p !== I18N) {
      acc.push(p);
    }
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

/**
 * Whether a key resolves in a locale tree.
 *
 * A count-bearing key is accepted when the locale carries the `_one` /
 * `_other` pair rather than a bare base key, because that is what i18next
 * itself resolves at runtime. Without this, correct French — « 1 lit ouvert »
 * next to « 3 lits ouverts » — reads as a missing translation, and the
 * tempting fix is to delete the singular. That is how « 1 chambres agrandies »
 * gets into a hospital's printed crisis report.
 */
function resolveKey(tree, key) {
  const parts = key.split('.');
  const leaf = parts.pop();
  let node = tree;
  for (const part of parts) {
    if (node === null || typeof node !== 'object' || !(part in node)) return false;
    node = node[part];
  }
  if (node === null || typeof node !== 'object') return false;
  if (leaf in node) return true;
  return `${leaf}_one` in node && `${leaf}_other` in node;
}

function isObject(tree, key) {
  let node = tree;
  for (const part of key.split('.')) {
    if (node === null || typeof node !== 'object' || !(part in node)) return false;
    node = node[part];
  }
  return node !== null && typeof node === 'object';
}

/**
 * Plural-category coverage — the check `resolveKey` cannot make.
 *
 * `resolveKey` accepts a key when `_one` and `_other` are present. That is
 * the shape French needs, and treating it as the shape every language needs
 * is what let a real defect ship: i18next resolves plurals through
 * `Intl.PluralRules`, Polish declares one/few/many/other, and a Polish
 * locale carrying only `_one`/`_other` has no key for the suffix i18next
 * asks for at count=2. The lookup does not stop and error — it walks past
 * the whole locale and lands on `fallbackLng`, so a Polish coordinator
 * reads a French crisis report and a French import summary, mid-screen,
 * with `<html lang>` still saying `pl`.
 *
 * So: for every plural family in a locale, ask `Intl` which categories it
 * will actually be asked for across a representative range of counts, and
 * require each of those to be present.
 *
 * Reachable, not merely declared. Spanish, Italian and French all declare a
 * `many` category, but `select()` never returns it for plain integers — it
 * is for compact formatting like « 100 mil » — so demanding `_many` there
 * would only add dead keys nobody renders.
 */
const PLURAL_PROBE = Array.from({ length: 201 }, (_, n) => n);

function pluralGaps(code, tree) {
  const rules = new Intl.PluralRules(code);

  // base dotted path -> suffixes present at that path
  const families = new Map();
  const walk = (node, trail) => {
    for (const [k, v] of Object.entries(node)) {
      if (v !== null && typeof v === 'object') {
        walk(v, [...trail, k]);
        continue;
      }
      const m = /^(.*)_(zero|one|two|few|many|other)$/.exec(k);
      if (!m) continue;
      const base = [...trail, m[1]].join('.');
      if (!families.has(base)) families.set(base, new Set());
      families.get(base).add(m[2]);
    }
  };
  walk(tree, []);

  const gaps = [];
  for (const [base, present] of families) {
    for (const n of PLURAL_PROBE) {
      const cat = rules.select(n);
      if (!present.has(cat)) gaps.push(`${base}_${cat}`);
    }
  }
  return [...new Set(gaps)].sort();
}

/**
 * Resolving a template key's interpolated value, where the source allows it.
 *
 * A template key used to be checked only as far as its static prefix, which
 * means `t(`hk.state.${s}`)` passed on the strength of `hk.state` existing
 * while the dropdown it fed offered `inspected` — a state that had been
 * retired, and whose translation had been retired with it. The prefix was
 * fine; the value was the whole problem, and it was sitting right there in
 * the file as a literal array.
 *
 * So: read the file's literal string arrays, bind the params of
 * `ARR.map((p) =>` to them, and check each member under the prefix.
 *
 * The binding is positional, not by name. Binding `k` to an array in a flat
 * map looked fine until one file used `k` for the weights on one line and for
 * the escalate codes on the next — the second overwrote the first and every
 * weight got checked against the escalate names, inventing three missing keys
 * that were never missing. So each binding carries the extent of the `map`
 * call it came from, and a translation resolves through the innermost one
 * that actually encloses it.
 *
 * Narrow on purpose: a computed or API-sourced value stays unchecked, because
 * guessing at it would produce findings nobody can act on.
 */
function literalArrays(src) {
  const arrays = new Map();
  const DECL =
    /(?:const|let)\s+([A-Za-z_$][\w$]*)\s*(?::[^=;]*)?=\s*\[([\s\S]*?)\]/g;
  let m;
  while ((m = DECL.exec(src)) !== null) {
    const items = [...m[2].matchAll(/['"]([^'"]+)['"]/g)].map((x) => x[1]);
    if (items.length) arrays.set(m[1], items);
  }

  // Each `.map((p) =>` and friends, with the span of the call it opens.
  const bindings = [];
  const BIND =
    /([A-Za-z_$][\w$]*)\s*\.\s*(?:map|forEach|filter|find|some|every|flatMap)\s*\(/g;
  while ((m = BIND.exec(src)) !== null) {
    const items = arrays.get(m[1]);
    if (!items) continue;
    const open = m.index + m[0].length - 1;
    const end = spanEnd(src, open);
    const head = src.slice(open + 1, Math.min(end, src.length));
    const param = head.match(/^\s*\(?\s*([A-Za-z_$][\w$]*)/);
    if (param) bindings.push({ param: param[1], items, start: open, end });
  }
  return bindings;
}

/**
 * Index just past the bracket that closes the one at `open`.
 *
 * Brackets are counted, strings and template literals are skipped, because a
 * `{` inside a label would otherwise end the span early and drop a binding
 * that was really there.
 */
function spanEnd(src, open) {
  const pairs = { '(': ')', '[': ']', '{': '}' };
  const close = pairs[src[open]];
  if (!close) return src.length;
  let depth = 0;
  let i = open;
  while (i < src.length) {
    const ch = src[i];
    if (ch === "'" || ch === '"' || ch === '`') {
      i = skipString(src, i, ch);
      continue;
    }
    if (ch === close) {
      depth -= 1;
      if (depth === 0) return i + 1;
    } else if (pairs[ch]) {
      depth += 1;
    }
    i += 1;
  }
  return src.length;
}

/** Index just past the string literal starting at `i` with quote `q`. */
function skipString(src, i, q) {
  let j = i + 1;
  while (j < src.length) {
    if (src[j] === '\\') {
      j += 2;
      continue;
    }
    if (src[j] === q) return j + 1;
    j += 1;
  }
  return j;
}

/** The array a template's interpolated identifier draws from, at this spot. */
function domainFor(bindings, ident, at) {
  let best = null;
  for (const b of bindings) {
    if (b.param !== ident || b.start > at || b.end <= at) continue;
    if (!best || b.start > best.start) best = b;
  }
  return best ? best.items : null;
}

/** The single `${ident}` in a template, if that is all it interpolates. */
function soleInterpolation(raw) {
  // `[^$]*` on the prefix keeps a nested interpolation from being mistaken
  // for the sole one: `a${x}.${y}` must not resolve as `y`.
  const one = raw.match(/^([^$]*)\$\{([A-Za-z_$][\w$]*)\}$/);
  return one ? one[2] : null;
}

const locales = loadLocales();

/**
 * A locale file that is not listed in `LANGUAGES` is unreachable: translated,
 * shipped, never rendered. A `LANGUAGES` entry with no file behind it is worse
 * — the selector offers the language and the tree it resolves to is empty, so
 * every string on screen falls back to French while `<html lang>` announces
 * something else. Neither shows up in the running app until someone happens to
 * look, so both are asserted here.
 */
const declared = (() => {
  const src = fs.readFileSync(I18N, 'utf8');
  const m = src.match(/export const LANGUAGES\s*=\s*\[([^\]]*)\]/);
  if (!m) throw new Error('could not find `export const LANGUAGES = [...]` in i18n.ts');
  return [...m[1].matchAll(/'([^']+)'/g)].map((x) => x[1]);
})();
const notDeclared = LOCALES.filter((l) => !declared.includes(l));
const notShipped = declared.filter((l) => !LOCALES.includes(l));
if (notDeclared.length) {
  console.error(
    `\nLocale file(s) not listed in LANGUAGES — translated but unreachable: ${notDeclared.join(', ')}`,
  );
  process.exitCode = 1;
}
if (notShipped.length) {
  console.error(
    `\nLANGUAGES entries with no locale file — the selector would render an empty tree: ${notShipped.join(', ')}`,
  );
  process.exitCode = 1;
}

const files = walk(SRC);
const missing = [];
const unchecked = [];
let checked = 0;

for (const file of files) {
  const src = fs.readFileSync(file, 'utf8');
  const lines = src.split('\n');
  const bindings = literalArrays(src);
  let m;
  CALL.lastIndex = 0;
  while ((m = CALL.exec(src)) !== null) {
    const [, quote, raw] = m;
    const lineNo = src.slice(0, m.index).split('\n').length;
    const where = `${path.relative(ROOT, file)}:${lineNo}`;

    if (quote === '`' && raw.includes('${')) {
      // A template key can only be checked as far as its static prefix. The
      // prefix has to be a real branch; beyond that we cannot know the key
      // without running the app, so it is listed rather than asserted —
      // unless the interpolated value is a literal array we can read.
      const prefix = raw.slice(0, raw.indexOf('${')).replace(/\.$/, '');
      if (!prefix) {
        unchecked.push({ where, key: raw, why: 'no static prefix at all' });
        continue;
      }
      const badPrefix = LOCALES.filter((l) => !isObject(locales[l], prefix));
      if (badPrefix.length) {
        missing.push({ where, key: prefix + '.…', locales: badPrefix, kind: 'dynamic prefix' });
        continue;
      }

      const ident = soleInterpolation(raw);
      const domain = ident ? domainFor(bindings, ident, m.index) : null;
      if (!domain) {
        unchecked.push({ where, key: raw, why: `value of \${${ident ?? '?'}} is not a literal array` });
        continue;
      }
      for (const member of domain) {
        checked += 1;
        const bad = LOCALES.filter((l) => !resolveKey(locales[l], `${prefix}.${member}`));
        if (bad.length) {
          missing.push({
            where,
            key: `${prefix}.${member}`,
            locales: bad,
            kind: `resolved from ${ident}`,
          });
        }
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
  console.log(`\nEvery translation call resolves in ${LOCALES.join(', ')}.`);
}

/**
 * Plural coverage runs over the shipped trees, not over the call sites: the
 * defect it catches is a locale that resolves every key the app asks for and
 * still renders the wrong language, because the suffix i18next appends is
 * the one that is missing.
 */
const pluralByLocale = new Map(LOCALES.map((l) => [l, pluralGaps(l, locales[l])]));
const reachable = (code) =>
  [...new Set(PLURAL_PROBE.map((n) => new Intl.PluralRules(code).select(n)))]
    .sort()
    .join(',');

console.log('\nPlural categories reachable per locale:');
for (const l of LOCALES) {
  const gaps = pluralByLocale.get(l);
  const status = gaps.length ? `MISSING ${gaps.length}` : 'complete';
  console.log(`  ${l}  [${reachable(l)}]  ${status}`);
}

const pluralGapsTotal = [...pluralByLocale.values()].reduce((n, g) => n + g.length, 0);
if (pluralGapsTotal) {
  console.error(`\n${pluralGapsTotal} plural form(s) the runtime will ask for and not find:`);
  for (const l of LOCALES) {
    const gaps = pluralByLocale.get(l);
    if (!gaps.length) continue;
    console.error(`  ${l}: ${gaps.join(', ')}`);
  }
  console.error(
    '\n  i18next looks up `<key>_<category>`, then `<key>`, then falls back to French.\n' +
      '  A missing category is not an error at runtime — the lookup leaves the locale\n' +
      '  entirely and renders French under a `<html lang>` that still says otherwise.\n' +
      '  Add the missing suffix(es); `_many` may copy `_other` where the genitive is\n' +
      '  the same form.',
  );
  process.exitCode = 1;
}
