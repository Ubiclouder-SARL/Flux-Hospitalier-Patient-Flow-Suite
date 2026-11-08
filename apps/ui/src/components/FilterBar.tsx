/**
 * The selection area, shared by every module.
 *
 * The bed cockpit established the design — filters in one bar, labels
 * above compact controls — and the rest of the app follows it so the
 * controls that narrow a list are always in the same place.
 *
 * The refresh button lives at the end of the bar, beside the filters.
 * It used to sit alone in the top-right corner of the page head, far
 * from where the work happens; here it is within reach of the hand that
 * just changed a filter.
 */
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from './Icon';

interface Props {
  /** The filter groups, in the order they should read. */
  children?: ReactNode;
  onRefresh: () => void;
  /** Disables the refresh button while a load is in flight. */
  busy?: boolean;
}

export function FilterBar({ children, onRefresh, busy }: Props) {
  const { t } = useTranslation();
  return (
    <div className="filter-bar">
      {children}
      <span className="filter-spacer" aria-hidden="true" />
      <button className="filter-refresh" disabled={busy} onClick={() => onRefresh()}>
        <Icon name="rotate" size={13} className={busy ? 'spin' : undefined} />
        {t('common.retry')}
      </button>
    </div>
  );
}
