/**
 * Scope for the transport module.
 *
 * A move has two ends, and a ward cares about both: the patient it is
 * sending out and the one it has to receive. Matching only the origin would
 * hide every inbound transfer from the ward that has to be ready for it,
 * which is the half of the list you cannot recover from late. So a request
 * belongs to a périmètre when either end does.
 */
import type { Bootstrap, TransportRequest } from '../../types';
import { unitInScope, type Scope } from '../../components/ScopePicker';

export function transportInScope(scope: Scope, r: TransportRequest, boot: Bootstrap): boolean {
  if (!scope) return true;
  return (
    unitInScope(scope, r.from_unit_id, boot) || unitInScope(scope, r.to_unit_id, boot)
  );
}
