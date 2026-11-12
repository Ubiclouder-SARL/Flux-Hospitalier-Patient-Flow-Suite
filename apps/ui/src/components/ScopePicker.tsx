/**
 * The organisational scope, as one cascading control.
 *
 * The hospital hierarchy is Hôpital ▸ Bâtiment ▸ Pôle ▸ Unité. Rather than
 * four dropdowns that each add a row to the filter bar, the whole tree is a
 * single select with indented options: pick a building to scope to the
 * building, a pole to scope to the pole, a unit to scope to the unit. The
 * same control sits in every module's filter bar, so "where am I looking"
 * is answered the same way everywhere.
 *
 * Specialty is deliberately NOT here. It is a property of the patient, not
 * of the place -- a unit can host another unit's specialty as overflow -- so
 * it belongs with the attribute filters, not with the scope. Keeping the two
 * apart is what stops the unit filter and the specialty filter from reading
 * as the same control twice.
 */
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { Bootstrap } from '../types';

/**
 * A selected scope node, encoded so a single string carries both the level
 * and the id: `""` (everything), `h:<id>`, `b:<id>`, `p:<id>`, `u:<id>`.
 */
export type Scope = string;

const NBSP = '\u00A0';

function splitScope(scope: Scope): [string, string] {
  const i = scope.indexOf(':');
  return i < 0 ? [scope, ''] : [scope.slice(0, i), scope.slice(i + 1)];
}

/**
 * Pick the right language out of a seeded name.
 *
 * Buildings and poles are seeded as one trilingual string ("FR / EN / DE");
 * units and the hospital are single-language. Split on the separator and take
 * the segment for the current language; anything that doesn't match the
 * pattern is returned untouched, so a plain name never breaks.
 */
export function nameInLang(name: string, lang: string): string {
  const parts = name.split(' / ');
  if (parts.length === 3) {
    const idx = lang.startsWith('en') ? 1 : lang.startsWith('de') ? 2 : 0;
    return parts[idx];
  }
  return name;
}

/** The set of unit ids a scope covers. Empty scope means every unit. */
export function scopeUnitIds(scope: Scope, boot: Bootstrap): string[] {
  if (!scope) return boot.units.map((u) => u.id);
  const [kind, id] = splitScope(scope);
  switch (kind) {
    case 'u':
      return boot.units.filter((u) => u.id === id).map((u) => u.id);
    case 'p':
      return boot.units.filter((u) => u.pole_id === id).map((u) => u.id);
    case 'b': {
      const inBuilding = new Set(
        boot.poles.filter((p) => p.building_id === id).map((p) => p.id),
      );
      return boot.units.filter((u) => inBuilding.has(u.pole_id)).map((u) => u.id);
    }
    default:
      // A single hospital covers every unit we were given.
      return boot.units.map((u) => u.id);
  }
}

/**
 * Whether one unit passes the scope. Cheap predicate for client-side lists.
 *
 * A null unit means the row is not tied to a ward at all. Under an open scope
 * it passes; under a chosen périmètre it cannot, because there is no place to
 * match against — silently keeping it would put unassigned rows in every
 * building's view.
 */
export function unitInScope(scope: Scope, unitId: string | null | undefined, boot: Bootstrap): boolean {
  if (!scope) return true;
  if (!unitId) return false;
  const [kind, id] = splitScope(scope);
  switch (kind) {
    case 'u':
      return unitId === id;
    case 'p':
      return boot.units.find((u) => u.id === unitId)?.pole_id === id;
    case 'b': {
      const unit = boot.units.find((u) => u.id === unitId);
      const pole = unit && boot.poles.find((p) => p.id === unit.pole_id);
      return pole?.building_id === id;
    }
    default:
      return true;
  }
}

/**
 * The units an export should be narrowed to, given the screen's scope.
 *
 * `undefined` means "do not narrow" — the server then applies the caller's
 * own visible scope, which is right when the screen is showing everything.
 *
 * The empty scope deliberately yields `undefined` rather than every unit id:
 * `scopeUnitIds('')` returns the whole hospital, and sending a few hundred
 * ids to mean "no filter" would put a ceiling on how big a hospital this
 * can ever be.
 */
export function exportUnits(scope: Scope, boot: Bootstrap): string[] | undefined {
  return scope ? scopeUnitIds(scope, boot) : undefined;
}

interface Props {
  boot: Bootstrap;
  value: Scope;
  onChange: (scope: Scope) => void;
  /** id for the <label>/<select> pairing. */
  id?: string;
}

export function ScopePicker({ boot, value, onChange, id }: Props) {
  const { t, i18n } = useTranslation();

  const options = useMemo(() => {
    const out: { value: string; label: string }[] = [];
    const pad = (n: number) => NBSP.repeat(n * 2);
    if (boot.hospital) {
      out.push({ value: `h:${boot.hospital.id}`, label: nameInLang(boot.hospital.name, i18n.language) });
      for (const b of boot.buildings) {
        out.push({ value: `b:${b.id}`, label: `${pad(1)}${nameInLang(b.name, i18n.language)}` });
        for (const p of boot.poles.filter((p) => p.building_id === b.id)) {
          out.push({ value: `p:${p.id}`, label: `${pad(2)}${nameInLang(p.name, i18n.language)}` });
          for (const u of boot.units.filter((u) => u.pole_id === p.id)) {
            out.push({ value: `u:${u.id}`, label: `${pad(3)}${nameInLang(u.name, i18n.language)}` });
          }
        }
      }
    }
    return out;
  }, [boot, i18n.language]);

  return (
    <div className="filter-group scope-group">
      <label htmlFor={id}>{t('scope.label')}</label>
      <select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="">{t('scope.all')}</option>
        {options.map((o) => (
          <option key={o.value} value={o.value}>
            {o.label}
          </option>
        ))}
      </select>
    </div>
  );
}
