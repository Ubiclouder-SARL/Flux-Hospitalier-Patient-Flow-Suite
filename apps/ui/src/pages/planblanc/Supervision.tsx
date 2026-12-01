/**
 * Supervision — the gate that runs during the crisis.
 *
 * Every off-rule placement raised here shows up on this screen. The gate is
 * deliberately soft: the victim is already placed when the request appears,
 * because a blocked admission is worse than a delayed approval. What this
 * screen guarantees is that the deviation cannot be quietly forgotten — the
 * return-to-normal checklist refuses to close while anything is pending.
 *
 * The four-eyes rule is enforced by the server, not here: the person who
 * raised the deviation cannot clear it, and only a `supervision_approver`
 * (or admin) can decide at all. The UI reflects that by enabling the buttons
 * only for a user whose granted role can act, and showing why they are greyed
 * otherwise — but the refusal is the server's, so a hand-crafted request
 * cannot get around it either.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import { ActivationPicker, usePbActivations } from './shared';
import type { Bootstrap, CurrentUser, ModuleView, PbSupervisionRequest } from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

export function PbSupervisionPage({ boot, user, module }: Props) {
  const { t } = useTranslation();
  const picker = usePbActivations();
  const [requests, setRequests] = useState<PbSupervisionRequest[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notes, setNotes] = useState<Record<string, string>>({});

  const canDecide = user.role === 'admin' || module.granted_role === 'supervision_approver';

  const load = useCallback(async () => {
    if (!picker.activeId) {
      setRequests([]);
      return;
    }
    try {
      setRequests(await api.planblanc.supervision(picker.activeId));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [picker]);

  useEffect(() => {
    void load();
  }, [load]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['planblanc.']), () => void load());

  async function decide(req: PbSupervisionRequest, decision: 'approve' | 'refuse') {
    if (!picker.activeId) return;
    setBusy(true);
    try {
      const note = notes[req.id] || null;
      if (decision === 'approve') {
        await api.planblanc.approveSupervision(picker.activeId, req.id, note);
      } else {
        await api.planblanc.refuseSupervision(picker.activeId, req.id, note);
      }
      await load();
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const pending = requests.filter((r) => r.status === 'pending').length;

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.supervision.title')}</h1>
        <div className="controls">
          <ExportButton dataset="pb_supervision" />
          <PrintButton
            doc={() => ({
              title: t('print.pb.supervision.title'),
              landscape: true,
              tables: [
                {
                  columns: [
                    t('pb.supervision.patient'),
                    t('pb.supervision.kind'),
                    t('pb.supervision.unit'),
                    t('pb.supervision.reason'),
                    t('pb.supervision.status'),
                    t('pb.supervision.requestedBy'),
                    t('pb.supervision.decidedBy'),
                  ],
                  rows: requests.map((r) => [
                    r.patient_name,
                    t(`pb.supKind.${r.kind}`),
                    r.unit_label ?? '—',
                    r.reason,
                    t(`pb.decision.${r.status}`),
                    r.requested_by_name ?? '—',
                    r.decided_by_name ?? '—',
                  ]),
                },
              ],
              signature: t('pb.trigger.signature'),
            })}
          />
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} busy={busy}>
        <ActivationPicker state={picker} />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {!canDecide && (
        <p className="pb-hint">
          {t('pb.supervision.readOnly', { role: module.granted_role ?? t('pb.trigger.none') })}
        </p>
      )}

      {!picker.activeId ? (
        <div className="card">
          <div className="empty">{t('pb.triage.noActivation')}</div>
        </div>
      ) : (
        <div className="card">
          <h2>
            {t('pb.supervision.list')}{' '}
            {pending > 0 && <span className="pb-badge pb-badge-pending">{pending}</span>}
          </h2>
          {requests.length === 0 ? (
            <div className="empty">{t('common.noResults')}</div>
          ) : (
            <table>
              <thead>
                <tr>
                  <th>{t('pb.supervision.patient')}</th>
                  <th>{t('pb.supervision.kind')}</th>
                  <th>{t('pb.supervision.unit')}</th>
                  <th>{t('pb.supervision.reason')}</th>
                  <th>{t('pb.supervision.status')}</th>
                  <th>{t('pb.supervision.requestedBy')}</th>
                  <th>{t('pb.supervision.decide')}</th>
                </tr>
              </thead>
              <tbody>
                {requests.map((r) => (
                  <tr key={r.id} className={r.status === 'pending' ? 'pb-pending' : undefined}>
                    <td>{r.patient_name}</td>
                    <td>{t(`pb.supKind.${r.kind}`)}</td>
                    <td>{r.unit_label ?? '—'}</td>
                    <td>{r.reason}</td>
                    <td>
                      <span className={`pb-badge pb-badge-${r.status}`}>
                        {t(`pb.decision.${r.status}`)}
                      </span>
                    </td>
                    <td>{r.requested_by_name ?? '—'}</td>
                    <td>
                      {r.status === 'pending' ? (
                        <div className="pb-decision">
                          <input
                            type="text"
                            placeholder={t('pb.supervision.notePlaceholder')}
                            value={notes[r.id] ?? ''}
                            disabled={busy || !canDecide}
                            aria-label={`${t('common.notes')} ${r.patient_name}`}
                            onChange={(e) => setNotes((n) => ({ ...n, [r.id]: e.target.value }))}
                          />
                          <button
                            className="primary"
                            disabled={busy || !canDecide}
                            onClick={() => void decide(r, 'approve')}
                          >
                            {t('common.approve')}
                          </button>
                          <button
                            className="ghost danger"
                            disabled={busy || !canDecide}
                            onClick={() => void decide(r, 'refuse')}
                          >
                            {t('common.refuse')}
                          </button>
                        </div>
                      ) : (
                        <span className="muted">
                          {r.decided_by_name ?? '—'}
                          {r.decided_at ? ` · ${printStamp(r.decided_at)}` : ''}
                        </span>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      )}
    </>
  );
}