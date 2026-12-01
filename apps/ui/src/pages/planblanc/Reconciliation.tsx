/**
 * Reconciliation — the return-to-normal checklist.
 *
 * "Retour au mode normal" is not a button, it is a list of things that must
 * be true first. This screen is that list, computed from the tables rather
 * than a checkbox somebody ticks: unresolved Supervision deviations,
 * unapproved identity corrections, crisis stays still occupied, consultations
 * still open, victims still wearing a PB code with no approved name.
 *
 * The point of deriving it is that it cannot lie. A hand-maintained checklist
 * drifts from reality the moment someone forgets a line; this reads the same
 * rows the rest of the chain writes, so `ready` means exactly what it says.
 * It is deliberately not wired to block the lift — the crisis manager still
 * decides when to end the surge — but it tells them, honestly, what is still
 * outstanding when they ask.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { FilterBar } from '../../components/FilterBar';
import { SummaryStrip } from '../../components/SummaryStrip';
import { ActivationPicker, usePbActivations } from './shared';
import type { Bootstrap, CurrentUser, ModuleView, PbReconciliation } from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

export function PbReconciliationPage({ boot }: Props) {
  const { t } = useTranslation();
  const picker = usePbActivations();
  const [rec, setRec] = useState<PbReconciliation | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!picker.activeId) {
      setRec(null);
      return;
    }
    setBusy(true);
    try {
      setRec(await api.planblanc.reconciliation(picker.activeId));
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }, [picker.activeId]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['planblanc.']), () => void load());

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.recon.title')}</h1>
      </div>

      <FilterBar onRefresh={() => void load()} busy={busy}>
        <ActivationPicker state={picker} />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      {!picker.activeId || !rec ? (
        <div className="card">
          <div className="empty">{t('pb.triage.noActivation')}</div>
        </div>
      ) : (
        <>
          <div className={`card pb-recon-banner ${rec.ready ? 'ok' : 'warn'}`}>
            <h2>
              {rec.ready
                ? t('pb.recon.readyTitle')
                : t('pb.recon.notReadyTitle')}
            </h2>
            <p className="muted">
              {rec.ready ? t('pb.recon.readyBody') : t('pb.recon.notReadyBody')}
            </p>
          </div>

          <SummaryStrip
            stats={[
              {
                value: rec.pending_supervision,
                label: t('pb.recon.pendingSupervision'),
                tone: rec.pending_supervision > 0 ? 'warn' : undefined,
              },
              {
                value: rec.pending_corrections,
                label: t('pb.recon.pendingCorrections'),
                tone: rec.pending_corrections > 0 ? 'warn' : undefined,
              },
              {
                value: rec.active_crisis_stays,
                label: t('pb.recon.activeStays'),
                tone: rec.active_crisis_stays > 0 ? 'warn' : undefined,
              },
              {
                value: rec.open_consultations,
                label: t('pb.recon.openConsultations'),
                tone: rec.open_consultations > 0 ? 'warn' : undefined,
              },
              {
                value: rec.pb_victims_unreconciled,
                label: t('pb.recon.unreconciled'),
                tone: rec.pb_victims_unreconciled > 0 ? 'warn' : undefined,
              },
            ]}
          />

          <div className="card">
            <h2>{t('pb.recon.checklist')}</h2>
            <ul className="pb-checklist">
              <CheckItem done={rec.pending_supervision === 0} label={t('pb.recon.checkSupervision')} />
              <CheckItem done={rec.pending_corrections === 0} label={t('pb.recon.checkCorrections')} />
              <CheckItem done={rec.active_crisis_stays === 0} label={t('pb.recon.checkStays')} />
              <CheckItem done={rec.open_consultations === 0} label={t('pb.recon.checkConsultations')} />
              <CheckItem
                done={rec.pb_victims_unreconciled === 0}
                label={t('pb.recon.checkUnreconciled')}
              />
            </ul>
          </div>
        </>
      )}
    </>
  );
}

function CheckItem({ done, label }: { done: boolean; label: string }) {
  return (
    <li className={done ? 'done' : 'open'}>
      <span aria-hidden>{done ? '✓' : '○'}</span> {label}
    </li>
  );
}