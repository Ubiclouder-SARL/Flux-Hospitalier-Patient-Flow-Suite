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
 *
 * `actions` sits immediately before the refresh button, on the far side
 * of the spacer. That position is the reason the slot exists: export and
 * print belong with the filters, not off in a page header, because the
 * file you get out is the file you were looking at. A control placed
 * away from the filters invites exporting the wrong scope.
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
  /** Export / print controls, rendered right before the refresh. */
  actions?: ReactNode;
}

export function FilterBar({ children, onRefresh, busy, actions }: Props) {
  const { t } = useTranslation();
  return (
    <div className="filter-bar">
      {children}
      <span className="filter-spacer" aria-hidden="true" />
      {actions}
      <button className="filter-refresh" disabled={busy} onClick={() => onRefresh()}>
        <Icon name="rotate" size={13} className={busy ? 'spin' : undefined} />
        {t('common.retry')}
      </button>
    </div>
  );
}
