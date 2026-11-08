/**
 * The negotiation board.
 *
 * A unit that cannot house its own patient asks for a bed elsewhere. Proposals
 * come back ranked by the scoring engine; declining one requires a reason, and
 * anything unanswered past its due time is visible as overdue. The reason
 * requirement is the point of the screen — it is what turns a refusal into
 * something the next shift can learn from.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, unitInScope } from '../components/ScopePicker';
import { SummaryStrip } from '../components/SummaryStrip';
import type { BedRequest, Bootstrap, PatientView } from '../types';
import { inputToIso, zonedInputValue } from '../hospitalTime';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

export function NegotiationPage({ boot, user }: Props) {
  const { t } = useTranslation();
  const [requests, setRequests] = useState<BedRequest[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [showNew, setShowNew] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [scope, setScope] = useState('');

  const load = useCallback(async () => {
    try {
      setRequests(await api.requests());
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  // Requests and the bed board move together: a new request, an accept/decline,
  // or any bed change that alters the ranked proposals should all refresh this
  // screen live rather than on a timer.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  const canAct = user.role !== 'viewer';

  // The périmètre here is the requesting unit — whose bedless patient this is —
  // not where the proposals happen to land. A coordinator watching their own
  // ward wants the asks that came out of it, wherever the beds were found.
  const visible = useMemo(
    () => requests.filter((r) => unitInScope(scope, r.origin_unit_id, boot)),
    [requests, scope, boot],
  );

  const proposalsShown = useMemo(
    () => visible.reduce((n, r) => n + r.proposals.length, 0),
    [visible],
  );

  const overdueShown = useMemo(() => visible.filter((r) => r.overdue).length, [visible]);

  async function act(id: string, verb: 'accept' | 'decline' | 'escalate') {
    let reason: string | null = null;
    if (verb !== 'accept') {
      const entered = window.prompt(t('common.reason'));
      if (!entered) return;
      reason = entered;
    }
    setBusyId(`${id}:${verb}`);
    try {
      if (verb === 'accept') await api.acceptRequest(id);
      else if (verb === 'decline') await api.declineRequest(id, reason ?? '');
      else await api.escalateRequest(id, reason ?? '');
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusyId(null);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('negotiation.title')}</h1>
        <div className="controls">
          {canAct && (
            <button className="primary" onClick={() => setShowNew(true)}>
              {t('negotiation.newRequest')}
            </button>
          )}
          <button onClick={() => void load()}>{t('common.retry')}</button>
        </div>
      </div>

      <FilterBar onRefresh={() => void load()}>
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="neg-scope" />
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      {showNew && (
        <NewRequest
          tz={boot.hospital?.timezone}
          onClose={() => setShowNew(false)}
          onCreated={() => {
            setShowNew(false);
            void load();
          }}
        />
      )}

      <SummaryStrip
        stats={[
          { value: visible.length, label: t('negotiation.requestsShown') },
          { value: proposalsShown, label: t('negotiation.proposalsShown') },
          {
            value: overdueShown,
            label: t('negotiation.overdue'),
            tone: overdueShown > 0 ? 'warn' : 'default',
          },
        ]}
      />

      <div className="card">
        <h2>{t('negotiation.openRequests')}</h2>
        {visible.length === 0 ? (
          <div className="empty">{t('negotiation.noRequests')}</div>
        ) : (
          visible.map((r) => (
            <div className="card" key={r.id} style={{ borderLeft: '4px solid var(--accent)' }}>
              <div className="row wrap">
                <strong>{r.patient_name}</strong>
                <span className="muted">{r.requester}</span>
                <span className="chip">{t('negotiation.requiredGrade')}: {r.required_grade}</span>
                <span className="chip">
                  {t('negotiation.neededAt')} {new Date(r.needed_at).toLocaleDateString()}
                </span>
                {r.overdue && <span className="badge block">{t('negotiation.overdue')}</span>}
                <span className="badge info" style={{ marginLeft: 'auto' }}>
                  {r.status}
                </span>
              </div>
              {r.reason && <p className="muted">{r.reason}</p>}

              {r.proposals.length > 0 && (
                <>
                  <h3>{t('negotiation.proposals')}</h3>
                  <table>
                    <thead>
                      <tr>
                        <th>{t('admin.blocks.bed')}</th>
                        <th>{t('common.of')}</th>
                        <th>{t('common.grade')}</th>
                        <th>{t('negotiation.score')}</th>
                        {canAct && <th>{t('common.actions')}</th>}
                      </tr>
                    </thead>
                    <tbody>
                      {r.proposals.map((p) => (
                        <tr key={p.id}>
                          <td>{p.bed_label}</td>
                          <td className="muted">{p.unit_name}</td>
                          <td>{p.grade}</td>
                          <td>{p.score.toFixed(1)}</td>
                          {canAct && (
                            <td>
                              <div className="row">
                                <button
                                  className="primary"
                                  disabled={busyId === `${r.id}:accept`}
                                  onClick={() => void act(r.id, 'accept')}
                                >
                                  {t('negotiation.accept')}
                                </button>
                                <button
                                  disabled={busyId === `${r.id}:decline`}
                                  onClick={() => void act(r.id, 'decline')}
                                >
                                  {t('negotiation.decline')}
                                </button>
                              </div>
                            </td>
                          )}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </>
              )}

              {canAct && r.status === 'submitted' && (
                <div className="row" style={{ marginTop: '0.6rem' }}>
                  <button onClick={() => void act(r.id, 'escalate')}>
                    {t('negotiation.escalate')}
                  </button>
                </div>
              )}
            </div>
          ))
        )}
      </div>
    </>
  );
}

function NewRequest({
  tz,
  onClose,
  onCreated,
}: {
  /** The hospital's zone: "needed at 15:00" means 15:00 here, not at the browser. */
  tz?: string;
  onClose: () => void;
  onCreated: () => void;
}) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const [patients, setPatients] = useState<PatientView[]>([]);
  const [patient, setPatient] = useState<PatientView | null>(null);
  const [neededAt, setNeededAt] = useState(() => zonedInputValue(tz));
  const [grade, setGrade] = useState('1');
  const [reason, setReason] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function search(q: string) {
    setQuery(q);
    setPatient(null);
    if (q.trim().length < 2) return setPatients([]);
    try {
      setPatients(await api.patients(q));
    } catch (e) {
      setError(String(e));
    }
  }

  async function submit() {
    if (!patient) return;
    setBusy(true);
    try {
      await api.createRequest({
        patient_id: patient.id,
        needed_at: inputToIso(neededAt, tz),
        required_grade: Number(grade),
        reason: reason || null,
      });
      onCreated();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h2>{t('negotiation.newRequest')}</h2>
        </div>
        <div className="modal-body stack">
          {error && <p className="error-text">{error}</p>}

          <div>
            <label>{t('entries.pickPatient')}</label>
            <input
              value={patient ? `${patient.first_name} ${patient.last_name}` : query}
              placeholder={t('entries.searchPatientPlaceholder')}
              onChange={(e) => void search(e.target.value)}
              disabled={!!patient}
            />
            {!patient && patients.length > 0 && (
              <table style={{ marginTop: '0.4rem' }}>
                <tbody>
                  {patients.slice(0, 6).map((p) => (
                    <tr key={p.id} style={{ cursor: 'pointer' }} onClick={() => setPatient(p)}>
                      <td>
                        {p.first_name} {p.last_name}
                      </td>
                      <td className="muted">{p.band_code}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>

          <div className="grid-controls">
            <div>
              <label>{t('negotiation.neededAt')}</label>
              <input
                type="datetime-local"
                value={neededAt}
                onChange={(e) => setNeededAt(e.target.value)}
              />
            </div>
            <div>
              <label>{t('negotiation.requiredGrade')}</label>
              <select value={grade} onChange={(e) => setGrade(e.target.value)}>
                {[1, 2, 3, 4, 5].map((g) => (
                  <option key={g} value={g}>
                    {g}
                  </option>
                ))}
              </select>
            </div>
          </div>

          <div>
            <label>
              {t('common.reason')} <span className="muted">({t('common.optional')})</span>
            </label>
            <textarea rows={3} value={reason} onChange={(e) => setReason(e.target.value)} />
          </div>
        </div>
        <div className="modal-foot">
          <button onClick={onClose}>{t('common.cancel')}</button>
          <button className="primary" disabled={!patient || busy} onClick={() => void submit()}>
            {t('negotiation.submit')}
          </button>
        </div>
      </div>
    </div>
  );
}
