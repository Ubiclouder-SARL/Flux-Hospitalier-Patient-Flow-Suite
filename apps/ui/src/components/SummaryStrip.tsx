/**
 * The running-total strip, shared by every module.
 *
 * The bed cockpit counts beds and the kitchen counts trays, but the reader is
 * doing the same thing in both places: taking the size of the job in before
 * opening a single row. So the strip is one component with one look — the
 * raised card surface and the compact type the cockpit established — rather
 * than a per-module guess that drifts.
 *
 * Counts describe the rows actually on screen, not the whole hospital. A
 * strip that ignored the active filters would disagree with the list under it,
 * and a number that disagrees with the thing next to it stops being read.
 */
import { useTranslation } from 'react-i18next';

export interface SummaryStat {
  /** The count. This is the loud part. */
  value: number;
  /**
   * Rendered right after the number, before the label. For a ratio like
   * "3 / 8 open wards", where the denominator is part of the figure rather
   * than part of what is being named.
   */
  suffix?: string;
  /** What is being counted. Doubles as the React key. */
  label: string;
  /**
   * `warn` raises the number for the things somebody is waiting on —
   * overdue orders, unticked required checks. Left unset for the neutral
   * counts, so the warning stays legible as a warning.
   */
  tone?: 'default' | 'warn';
  /**
   * Drop the stat entirely when it is zero. Used for alerts that only mean
   * something when present, so a clean ward does not spend its strip
   * advertising that nothing is wrong.
   */
  hideWhenZero?: boolean;
}

interface Props {
  stats: SummaryStat[];
}

export function SummaryStrip({ stats }: Props) {
  const { t } = useTranslation();
  const shown = stats.filter((s) => !(s.hideWhenZero && s.value === 0));
  if (shown.length === 0) {
    return (
      <div className="summary-strip">
        <span className="summary-stat">{t('common.noResults')}</span>
      </div>
    );
  }
  return (
    <div className="summary-strip">
      {shown.map((s) => (
        <span key={s.label} className={`summary-stat${s.tone === 'warn' ? ' warn' : ''}`}>
          <b>
            {s.value}
            {s.suffix ? ` ${s.suffix}` : ''}
          </b>{' '}
          {s.label}
        </span>
      ))}
    </div>
  );
}
