/**
 * The mobility scale, as one ordered control.
 *
 * Mobility is not a checkbox. What a ward, a porter and a driver each need to
 * know is *what has to be ready for this person*, and those answers sit on a
 * ladder: someone who walks unaided needs nothing, someone moved as a bed
 * needs a vehicle with somewhere to dock it.
 *
 * The order is the whole point. Picking a level further up the ladder always
 * implies everything below it — a stretcher patient also "needs a wheelchair"
 * in the sense the old boolean meant — so one field answers a question that
 * five independent flags could answer inconsistently.
 *
 * The scale stops short of anything clinical. It says how the person moves,
 * not why.
 */
import { useTranslation } from 'react-i18next';
import type { MobilityLevel } from '../types';
import { Icon } from './Icon';

/** Least supported first. Mirrors `pm_core::mobility::Mobility::ALL`. */
export const MOBILITY_LEVELS: MobilityLevel[] = [
  'autonomous',
  'walking_aid',
  'wheelchair',
  'stretcher',
  'bed_transfer',
];

const ICONS: Record<MobilityLevel, string> = {
  autonomous: 'walk',
  walking_aid: 'walker',
  wheelchair: 'wheelchair',
  stretcher: 'stretcher',
  bed_transfer: 'bed',
};

/** Position on the ladder, `autonomous` = 0. */
export function mobilityRank(level: MobilityLevel): number {
  const i = MOBILITY_LEVELS.indexOf(level);
  return i < 0 ? 0 : i;
}

/** Whether the patient travels seated in a wheelchair or worse. */
export function needsWheelchair(level: MobilityLevel): boolean {
  return mobilityRank(level) >= mobilityRank('wheelchair');
}

/** Whether the trip needs a surface to lie on rather than a seat. */
export function needsLying(level: MobilityLevel): boolean {
  return mobilityRank(level) >= mobilityRank('stretcher');
}

interface SelectProps {
  id: string;
  value: MobilityLevel;
  onChange: (level: MobilityLevel) => void;
  disabled?: boolean;
}

export function MobilitySelect({ id, value, onChange, disabled }: SelectProps) {
  const { t } = useTranslation();
  return (
    <select
      id={id}
      className="input"
      value={value}
      disabled={disabled}
      onChange={(e) => onChange(e.target.value as MobilityLevel)}
    >
      {MOBILITY_LEVELS.map((level) => (
        <option key={level} value={level}>
          {t(`mobility.${level}`)}
        </option>
      ))}
    </select>
  );
}

/** Read-only display, for tables and detail rows. */
export function MobilityBadge({ level }: { level: MobilityLevel }) {
  const { t } = useTranslation();
  return (
    <span className={`mobility-badge mobility-${level}`}>
      <Icon name={ICONS[level]} size={14} />
      {t(`mobility.${level}`)}
    </span>
  );
}
