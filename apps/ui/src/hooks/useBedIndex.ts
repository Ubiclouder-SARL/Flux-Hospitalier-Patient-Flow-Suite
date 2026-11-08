/**
 * A bed_id -> label index.
 *
 * Several screens know a bed by id but must show a human label. Rather than
 * widen every backend view to carry the label, we read it off the cockpit,
 * which already has the whole bed inventory. One request, reused everywhere.
 */
import { useCallback, useEffect, useState } from 'react';
import { api } from '../api';

export interface BedInfo {
  label: string;
  unitName: string;
  /** Kept so a screen can scope the bed list without re-reading the cockpit. */
  unitId: string;
}

export function useBedIndex() {
  const [index, setIndex] = useState<Record<string, BedInfo>>({});

  const refresh = useCallback(async () => {
    try {
      const cockpit = await api.cockpit();
      const next: Record<string, BedInfo> = {};
      for (const unit of cockpit.boards) {
        for (const room of unit.rooms) {
          for (const bed of room.beds) {
            next[bed.bed_id] = { label: bed.label, unitName: unit.name, unitId: unit.unit_id };
          }
        }
      }
      setIndex(next);
    } catch {
      // A missing index only degrades labels to raw ids; it is not worth
      // surfacing an error over.
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const label = useCallback(
    (id: string | null | undefined) => (id ? (index[id]?.label ?? id.slice(0, 8)) : '—'),
    [index],
  );

  const unitName = useCallback(
    (id: string | null | undefined) => (id ? (index[id]?.unitName ?? '—') : '—'),
    [index],
  );

  const all = useCallback(() => Object.entries(index), [index]);

  return { index, refresh, label, unitName, all };
}
