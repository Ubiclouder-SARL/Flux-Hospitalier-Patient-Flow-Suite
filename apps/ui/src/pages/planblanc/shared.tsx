/**
 * Shared plumbing for the victim-chain screens.
 *
 * Triage, Supervision, Recoupement and Reconciliation all hang off an
 * activation and all need the same thing: the list of activations, the one
 * currently selected (defaulting to the live crisis), and a picker to change
 * it. Rather than copy the loader into four files — where it would drift four
 * ways — it lives here once.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { printStamp } from '../../print';
import type { PbActivation } from '../../types';

export interface PbActivationPickerState {
  activations: PbActivation[];
  activeId: string;
  setActiveId: (id: string) => void;
  activation: PbActivation | null;
  reload: () => Promise<void>;
}

export function usePbActivations(): PbActivationPickerState {
  const [activations, setActivations] = useState<PbActivation[]>([]);
  const [activeId, setActiveId] = useState<string>('');

  const reload = useCallback(async () => {
    try {
      const acts = await api.planblanc.activations(30);
      setActivations(acts);
      setActiveId((cur) => {
        if (cur && acts.some((a) => a.id === cur)) return cur;
        const running = acts.find((a) => a.status === 'active');
        return (running ?? acts[0])?.id ?? '';
      });
    } catch {
      // The page surfaces its own error; the picker just shows empty.
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const activation = activations.find((a) => a.id === activeId) ?? null;
  return { activations, activeId, setActiveId, activation, reload };
}

/** The activation dropdown every victim-chain screen leads with. */
export function ActivationPicker({
  state,
}: {
  state: PbActivationPickerState;
}) {
  const { t } = useTranslation();
  return (
    <div className="filter-group pb-activation-picker">
      <label htmlFor="pb-victim-act">{t('pb.capacity.activation')}</label>
      <select
        id="pb-victim-act"
        value={state.activeId}
        onChange={(e) => state.setActiveId(e.target.value)}
      >
        {state.activations.length === 0 && <option value="">{t('pb.status.none')}</option>}
        {state.activations.map((a) => (
          <option key={a.id} value={a.id}>
            {printStamp(a.triggered_at)} · {a.trigger_reason}
          </option>
        ))}
      </select>
      {state.activations.length === 0 && (
        <p className="pb-hint">{t('pb.picker.noActivation')}</p>
      )}
    </div>
  );
}