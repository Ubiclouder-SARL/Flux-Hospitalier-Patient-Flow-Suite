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
import type {
  BedRequest,
  Bootstrap,
  ExclusionGroup,
  PatientView,
  ProposeResult,
  RelaxItem,
  RequestBreakdown,
} from '../types';
import { inputToIso, zonedInputValue } from '../hospitalTime';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

/** The nine room attributes, in the order a room form lists them. */
const ATTRS = [
  'single',
  'private_bath',
  'window',
  'quiet',
  'near_nurses_base',
  'accessible',
  'bariatric',
  'isolation',
  'monitored',
] as const;

/** Authority order, used to name the one person who can actually act. */
const ROLE_ORDER = ['viewer', 'unit_coordinator', 'bed_manager', 'admin'];

function topRole(items: RelaxItem[]): string {
  return items.reduce(
    (acc, r) => (ROLE_ORDER.indexOf(r.role) > ROLE_ORDER.indexOf(acc) ? r.role : acc),
    items[0]?.role ?? 'admin',
  );
}

/**
 * What the exclusion analysis costs is one snapshot and one full ranking, so it
 * is fetched when someone asks about one request rather than for every row of
 * the list on every poll.
 */
function BreakdownPanel({ data, shown }: { data: RequestBreakdown; shown: number }) {
  const { t } = useTranslation();
  const excluded = data.evaluated - data.passing;

  const groupLabel = (g: ExclusionGroup) => {
    if (g.code === 'attribute_missing' && g.subject) {
      const attrs = g.subject
        .split(' + ')
        .map((a) => t(`roomAttr.${a}`))
        .join(' + ');
      return t('negotiation.bdMissing', { attrs });
    }
    return t(`negotiation.bdReason.${g.code}`);
  };

  return (
    <div
      style={{
        marginTop: '0.6rem',
        padding: '0.6rem',
        borderRadius: '6px',
        background: 'rgba(127, 127, 127, 0.10)',
      }}
    >
      <div className="row wrap">
        <span className="chip">
          {data.evaluated} {t('negotiation.bdEvaluated')}
        </span>
        <span className="badge info">
          {data.passing} {t('negotiation.bdPassing')}
        </span>
        <span className={excluded > 0 ? 'badge block' : 'badge info'}>
          {excluded} {t('negotiation.bdExcluded')}
        </span>
      </div>

      {data.excluded.length > 0 && (
        <table style={{ marginTop: '0.5rem' }}>
          <tbody>
            {data.excluded.map((g) => (
              <tr key={`${g.code}:${g.subject ?? ''}`}>
                <td style={{ width: '4rem' }}>
                  <strong>{g.count}</strong>
                </td>
                <td>{groupLabel(g)}</td>
                <td className="muted">
                  {g.override_role ? t(`role.${g.override_role}`) : t('negotiation.bdNoOverride')}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      {data.unblock.length > 0 && (
        <div style={{ marginTop: '0.6rem' }}>
          <h4>{t('negotiation.bdWouldUnblock')}</h4>
          <table>
            <tbody>
              {data.unblock.map((u) => {
                const what = u.relax
                  .map((r) =>
                    r.kind === 'attribute'
                      ? t(`roomAttr.${r.name}`)
                      : t(`negotiation.bdReason.${r.name}`),
                  )
                  .join(' + ');
                return (
                  <tr key={u.relax.map((r) => `${r.kind}:${r.name}`).join('+')}>
                    <td style={{ width: '4rem' }}>
                      <strong>+{u.count}</strong>
                    </td>
                    <td>
                      {t('negotiation.bdRelax')} {what}
                    </td>
                    <td className="muted">
                      {u.is_attributes
                        ? t('negotiation.bdByRequester')
                        : t(`role.${topRole(u.relax)}`)}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}

      {data.passing > shown && (
        <p className="muted" style={{ marginTop: '0.5rem' }}>
          {t('negotiation.bdCapped', { shown, n: data.passing })}
        </p>
      )}

      {data.earliest_release && (
        <p className="muted" style={{ marginTop: '0.5rem' }}>
          {t('negotiation.bdFirstRelease', {
            when: new Date(data.earliest_release).toLocaleString(),
          })}
        </p>
      )}

      {data.passing === 0 && data.unblock.length === 0 && (
        <p className="error-text" style={{ marginTop: '0.5rem' }}>
          {t('negotiation.bdNothingToRelax')}
        </p>
      )}
    </div>
  );
}

export function NegotiationPage({ boot, user }: Props) {
  const { t } = useTranslation();
  const [requests, setRequests] = useState<BedRequest[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [showNew, setShowNew] = useState(false);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [scope, setScope] = useState('');
  /** requestId -> undefined (never asked) | null (loading) | the breakdown. */
  const [breakdowns, setBreakdowns] = useState<Record<string, RequestBreakdown | null>>({});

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

  async function act(id: string, verb: 'accept' | 'decline' | 'escalate', proposalId?: string) {
    let reason: string | null = null;
    if (verb !== 'accept') {
      const entered = window.prompt(t('common.reason'));
      if (!entered) return;
      reason = entered;
    }
    setBusyId(`${id}:${verb}`);
    try {
      if (verb === 'accept') await api.acceptRequest(id, proposalId ?? '');
      else if (verb === 'decline') await api.declineRequest(id, reason ?? '');
      else await api.escalateRequest(id, reason ?? '');
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusyId(null);
    }
  }

  // Only a bed manager can run the ranking; the analysis itself is read-only
  // and useful to anyone who can see the request, including the coordinator
  // who filed it and wants to know why nothing came back.
  const canRank = user.role === 'admin' || user.role === 'bed_manager';

  async function rank(id: string) {
    setBusyId(`${id}:rank`);
    try {
      const res: ProposeResult = await api.proposeRequest(id, { limit: 5 });
      // Show the analysis the ranking just produced rather than fetching it
      // again: the two must describe the same pass or the counts drift apart.
      setBreakdowns((prev) => ({ ...prev, [id]: res.breakdown }));
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusyId(null);
    }
  }

  async function toggleBreakdown(id: string) {
    if (breakdowns[id] !== undefined) {
      setBreakdowns((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
      return;
    }
    setBreakdowns((prev) => ({ ...prev, [id]: null }));
    try {
      const b = await api.requestBreakdown(id);
      setBreakdowns((prev) => ({ ...prev, [id]: b }));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
      setBreakdowns((prev) => {
        const next = { ...prev };
        delete next[id];
        return next;
      });
    }
  }

  // A blocking check that nobody can override is why a proposal is no longer
  // available. Anything with an override role is a decision, not a wall, so it
  // is left to the accept-time gate rather than hidden here.
  function blockingText(checks: BedRequest['proposals'][number]['checks']): string | null {
    const hard = checks.find((c) => c.severity === 'block' && !c.override_role);
    if (!hard) return null;
    const params: Record<string, string> = {};
    for (const [k, v] of hard.params) params[k] = k === 'attribute' ? t(`roomAttr.${v}`) : v;
    return t(hard.i18n_key, params);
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
          visible.map((r) => {
            const bd = breakdowns[r.id];
            return (
            <div className="card" key={r.id} style={{ borderLeft: '4px solid var(--accent)' }}>
              <div className="row wrap">
                <strong>{r.patient_name}</strong>
                <span className="muted">{r.requester}</span>
                <span className="chip">{t('negotiation.requiredGrade')}: {r.required_grade}</span>
                <span className="chip">
                  {t('negotiation.neededAt')} {new Date(r.needed_at).toLocaleDateString()}
                </span>
                {r.preset_code && (
                  <span className="chip">
                    {t('negotiation.preset')}: {r.preset_code}
                  </span>
                )}
                {r.required_attrs.map((a) => (
                  <span className="chip" key={a}>
                    {t(`roomAttr.${a}`)}
                  </span>
                ))}
                {r.overdue && <span className="badge block">{t('negotiation.overdue')}</span>}
                <span className="badge info" style={{ marginLeft: 'auto' }}>
                  {r.status}
                </span>
              </div>
              {r.reason && <p className="muted">{r.reason}</p>}

              <div className="row wrap" style={{ marginTop: '0.5rem' }}>
                {canRank && (r.status === 'submitted' || r.status === 'proposed') && (
                  <button disabled={busyId === `${r.id}:rank`} onClick={() => void rank(r.id)}>
                    {t('negotiation.rank')}
                  </button>
                )}
                <button onClick={() => void toggleBreakdown(r.id)}>
                  {bd === undefined ? t('negotiation.analyze') : t('negotiation.analyzeHide')}
                </button>
              </div>
              {bd === null && (
                <p className="muted" style={{ marginTop: '0.4rem' }}>
                  {t('negotiation.analyzing')}
                </p>
              )}
              {bd && <BreakdownPanel data={bd} shown={r.proposals.length} />}

              {r.proposals.length > 0 && (
                <>
                  <h3>{t('negotiation.proposals')}</h3>
                  <table>
                    <thead>
                      <tr>
                        <th>{t('common.bed')}</th>
                        <th>{t('common.unit')}</th>
                        <th>{t('common.grade')}</th>
                        <th>{t('negotiation.score')}</th>
                        <th>{t('negotiation.available')}</th>
                        {canAct && <th>{t('common.actions')}</th>}
                      </tr>
                    </thead>
                    <tbody>
                      {r.proposals.map((p) => {
                        const blocked = blockingText(p.checks);
                        return (
                          <tr key={p.id} className={p.available ? undefined : 'muted'}>
                            <td>{p.bed_label}</td>
                            <td className="muted">{p.unit_name}</td>
                            <td>{p.grade}</td>
                            <td>{p.score.toFixed(1)}</td>
                            <td>
                              {p.available ? (
                                <span className="badge info">{t('negotiation.available')}</span>
                              ) : (
                                <span className="badge block" title={blocked ?? undefined}>
                                  {blocked ?? t('negotiation.unavailable')}
                                </span>
                              )}
                            </td>
                            {canAct && (
                              <td>
                                <div className="row">
                                  <button
                                    className="primary"
                                    disabled={!p.available || busyId === `${r.id}:accept`}
                                    onClick={() => void act(r.id, 'accept', p.id)}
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
                        );
                      })}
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
            );
          })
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
  const [required, setRequired] = useState<Set<string>>(() => new Set());
  const [preferred, setPreferred] = useState<Set<string>>(() => new Set());
  const [preset, setPreset] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  function toggle(
    setter: (fn: (prev: Set<string>) => Set<string>) => void,
    name: string,
  ) {
    setter((prev) => {
      const next = new Set(prev);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });
  }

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
        required_attrs: [...required],
        preferred_attrs: Object.fromEntries([...preferred].map((a) => [a, 1])),
        preset_code: preset || null,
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

          {/* What the room must have. This is the half the board was missing:
              a request could say "when" but not "with a bathroom". */}
          <div>
            <label>{t('negotiation.requiredAttrs')}</label>
            <div className="row wrap">
              {ATTRS.map((a) => (
                <label className="checkbox-line" key={a}>
                  <input
                    type="checkbox"
                    checked={required.has(a)}
                    onChange={() => toggle(setRequired, a)}
                  />
                  {t(`roomAttr.${a}`)}
                </label>
              ))}
            </div>
          </div>

          <div>
            <label>{t('negotiation.preferredAttrs')}</label>
            <div className="row wrap">
              {ATTRS.map((a) => (
                <label className="checkbox-line" key={a}>
                  <input
                    type="checkbox"
                    checked={preferred.has(a)}
                    onChange={() => toggle(setPreferred, a)}
                  />
                  {t(`roomAttr.${a}`)}
                </label>
              ))}
            </div>
          </div>

          <div>
            <label>{t('negotiation.preset')}</label>
            <select value={preset} onChange={(e) => setPreset(e.target.value)}>
              <option value="">{t('negotiation.presetNone')}</option>
              <option value="ehpad">{t('market.ehpad')}</option>
              <option value="handicap">{t('market.handicap')}</option>
              <option value="autisme">{t('market.autisme')}</option>
            </select>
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
