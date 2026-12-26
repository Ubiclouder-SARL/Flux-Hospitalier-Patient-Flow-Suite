/**
 * Rappels — who is being called, and what they said.
 *
 * Nominative on purpose. A recall that says "we need four more nurses" is a
 * request that gets argued with; a recall that says "Marie Dupont, IDE de
 * bloc, called at 06:40, says she can be here by 09:00" is a record. The
 * list is the thing that gets printed and put in a pocket, which is why the
 * print button is the first control on the page.
 *
 * The line this stops at: `expected_at` is the hour the person said they
 * could be here. It is not a shift, not a contract, not hours, not a rate,
 * not an astreinte roster, and not a plan for who covers their absence.
 * Those are other systems' work, and the moment this table starts holding
 * them it becomes a payroll record nobody audited.
 *
 * Anyone granted the module can work this list, including people who cannot
 * trigger or lift the plan. Putting the phone list behind the crisis
 * manager would queue it behind one person at exactly the moment the queue
 * needs to move.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { Bootstrap, CurrentUser, ModuleView, PbActivation, PbDelegation, PbRecall } from '../../types';
import { canCommand } from './Trigger';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

const STATUSES = ['to_call', 'called', 'acknowledged', 'unreachable', 'declined'] as const;

/** A `datetime-local` value for an instant, so the field shows wall time. */
function toLocalInput(iso: string | null): string {
  if (!iso) return '';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function PbRecallsPage({ boot, user, module }: Props) {
  const { t } = useTranslation();
  const [activations, setActivations] = useState<PbActivation[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [recalls, setRecalls] = useState<PbRecall[]>([]);
  const [delegations, setDelegations] = useState<PbDelegation[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [name, setName] = useState('');
  const [role, setRole] = useState('');
  const [contact, setContact] = useState('');
  const [note, setNote] = useState('');

  const [toName, setToName] = useState('');
  const [scopeText, setScopeText] = useState('');
  const [untilAt, setUntilAt] = useState('');

  const command = canCommand(user, module);

  const load = useCallback(async () => {
    try {
      const acts = await api.planblanc.activations(30);
      setActivations(acts);
      setActiveId((cur) => {
        if (cur && acts.some((a) => a.id === cur)) return cur;
        const running = acts.find((a) => a.status === 'active');
        return (running ?? acts[0])?.id ?? '';
      });
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!activeId) {
      setRecalls([]);
      setDelegations([]);
      return;
    }
    (async () => {
      try {
        const [r, d] = await Promise.all([
          api.planblanc.recalls(activeId),
          api.planblanc.delegations(activeId),
        ]);
        setRecalls(r);
        setDelegations(d);
        setError(null);
      } catch (e) {
        setError(String(e));
      }
    })();
  }, [activeId]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['recall.']), () => void load());

  const counts = useMemo(() => {
    const acc: Record<string, number> = {};
    for (const s of STATUSES) acc[s] = 0;
    for (const r of recalls) acc[r.status] = (acc[r.status] ?? 0) + 1;
    return acc;
  }, [recalls]);

  async function refresh() {
    if (!activeId) return;
    const [r, d] = await Promise.all([
      api.planblanc.recalls(activeId),
      api.planblanc.delegations(activeId),
    ]);
    setRecalls(r);
    setDelegations(d);
  }

  async function addRecall() {
    if (!activeId || !name.trim()) return;
    setBusy(true);
    try {
      await api.planblanc.addRecall(activeId, {
        full_name: name,
        role_label: role,
        contact: contact || null,
        note: note || null,
      });
      setName('');
      setRole('');
      setContact('');
      setNote('');
      await refresh();
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function patch(recall: PbRecall, body: Parameters<typeof api.planblanc.patchRecall>[2]) {
    setBusy(true);
    try {
      await api.planblanc.patchRecall(activeId, recall.id, body);
      await refresh();
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function addDelegation() {
    if (!activeId || !toName.trim() || !scopeText.trim()) return;
    setBusy(true);
    try {
      await api.planblanc.addDelegation(activeId, {
        to_name: toName,
        scope: scopeText,
        until_at: untilAt ? new Date(untilAt).toISOString() : null,
      });
      setToName('');
      setScopeText('');
      setUntilAt('');
      await refresh();
      setNotice(t('pb.recalls.delegated'));
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const activation = activations.find((a) => a.id === activeId) ?? null;

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.recalls.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.pb.recalls.title'),
              subtitle: activation
                ? `${t(`pb.status.${activation.status}`)} · ${activation.trigger_reason}`
                : undefined,
              landscape: true,
              tables: [
                {
                  heading: t('pb.recalls.list'),
                  columns: [
                    t('pb.recalls.name'),
                    t('pb.recalls.role'),
                    t('pb.recalls.contact'),
                    t('pb.recalls.status'),
                    t('pb.recalls.expected'),
                    t('pb.recalls.calledBy'),
                    t('common.notes'),
                  ],
                  rows: recalls.map((r) => [
                    r.full_name,
                    r.role_label || '—',
                    r.contact ?? '—',
                    t(`pb.recallStatus.${r.status}`),
                    r.expected_at ? printStamp(r.expected_at) : '—',
                    r.called_by_name ?? '—',
                    r.note ?? '—',
                  ]),
                },
                {
                  heading: t('pb.recalls.delegations'),
                  columns: [
                    t('pb.recalls.from'),
                    t('pb.recalls.to'),
                    t('pb.recalls.scope'),
                    t('pb.recalls.since'),
                    t('pb.recalls.until'),
                  ],
                  rows: delegations.map((d) => [
                    d.from_name ?? '—',
                    d.to_name,
                    d.scope,
                    printStamp(d.since),
                    d.until_at ? printStamp(d.until_at) : '—',
                  ]),
                },
              ],
              signature: t('pb.trigger.signature'),
            })}
          />
        </div>
      </div>

      <FilterBar
        onRefresh={() => void load()}
        busy={busy}
        actions={<ExportButton dataset="pb_recalls" />}
      >
        <div className="filter-group pb-activation-picker">
          <label htmlFor="pb-rec-act">{t('pb.capacity.activation')}</label>
          <select id="pb-rec-act" value={activeId} onChange={(e) => setActiveId(e.target.value)}>
            {activations.length === 0 && <option value="">{t('pb.status.none')}</option>}
            {activations.map((a) => (
              <option key={a.id} value={a.id}>
                {printStamp(a.triggered_at)} · {a.trigger_reason}
              </option>
            ))}
          </select>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {notice && <p className="ok-text">{notice}</p>}

      {!activeId ? (
        <div className="card">
          <div className="empty">{t('pb.recalls.none')}</div>
        </div>
      ) : (
        <>
          <SummaryStrip
            stats={STATUSES.map((s) => ({
              value: counts[s] ?? 0,
              label: t(`pb.recallStatus.${s}`),
              tone: s === 'to_call' ? ('warn' as const) : undefined,
            }))}
          />

          <div className="card">
            <h2>{t('pb.recalls.add')}</h2>
            <p className="muted">{t('pb.recalls.addHint')}</p>
            <div className="filter-bar">
              <div className="filter-group">
                <label htmlFor="pb-rec-name">{t('pb.recalls.name')}</label>
                <input
                  id="pb-rec-name"
                  type="text"
                  value={name}
                  disabled={busy}
                  onChange={(e) => setName(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rec-role">{t('pb.recalls.role')}</label>
                <input
                  id="pb-rec-role"
                  type="text"
                  value={role}
                  disabled={busy}
                  placeholder={t('pb.recalls.rolePlaceholder')}
                  onChange={(e) => setRole(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rec-contact">{t('pb.recalls.contact')}</label>
                <input
                  id="pb-rec-contact"
                  type="text"
                  value={contact}
                  disabled={busy}
                  onChange={(e) => setContact(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rec-note">{t('common.notes')}</label>
                <input
                  id="pb-rec-note"
                  type="text"
                  value={note}
                  disabled={busy}
                  onChange={(e) => setNote(e.target.value)}
                />
              </div>
              <button
                className="primary"
                disabled={busy || !name.trim()}
                onClick={() => void addRecall()}
              >
                {t('pb.recalls.addButton')}
              </button>
            </div>
          </div>

          <div className="card">
            <h2>{t('pb.recalls.list')}</h2>
            {recalls.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('pb.recalls.name')}</th>
                    <th>{t('pb.recalls.role')}</th>
                    <th>{t('pb.recalls.contact')}</th>
                    <th>{t('pb.recalls.status')}</th>
                    <th>{t('pb.recalls.expected')}</th>
                    <th>{t('pb.recalls.calledBy')}</th>
                    <th>{t('common.notes')}</th>
                  </tr>
                </thead>
                <tbody>
                  {recalls.map((r) => (
                    <tr key={r.id}>
                      <td>{r.full_name}</td>
                      <td>{r.role_label || '—'}</td>
                      <td>{r.contact ?? '—'}</td>
                      <td>
                        <select
                          value={r.status}
                          disabled={busy}
                          aria-label={`${t('pb.recalls.status')} ${r.full_name}`}
                          onChange={(e) => void patch(r, { status: e.target.value })}
                        >
                          {STATUSES.map((s) => (
                            <option key={s} value={s}>
                              {t(`pb.recallStatus.${s}`)}
                            </option>
                          ))}
                        </select>
                      </td>
                      <td>
                        <input
                          type="datetime-local"
                          value={toLocalInput(r.expected_at)}
                          disabled={busy}
                          aria-label={`${t('pb.recalls.expected')} ${r.full_name}`}
                          onChange={(e) =>
                            void patch(r, {
                              expected_at: e.target.value ? new Date(e.target.value).toISOString() : null,
                            })
                          }
                        />
                      </td>
                      <td>{r.called_by_name ?? '—'}</td>
                      <td>{r.note ?? '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>

          <div className="card">
            <h2>{t('pb.recalls.delegations')}</h2>
            <p className="muted">{t('pb.recalls.delegationsHint')}</p>
            <div className="filter-bar">
              <div className="filter-group">
                <label htmlFor="pb-del-to">{t('pb.recalls.to')}</label>
                <input
                  id="pb-del-to"
                  type="text"
                  value={toName}
                  disabled={busy || !command}
                  onChange={(e) => setToName(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-del-scope">{t('pb.recalls.scope')}</label>
                <input
                  id="pb-del-scope"
                  type="text"
                  value={scopeText}
                  disabled={busy || !command}
                  placeholder={t('pb.recalls.scopePlaceholder')}
                  onChange={(e) => setScopeText(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-del-until">{t('pb.recalls.until')}</label>
                <input
                  id="pb-del-until"
                  type="datetime-local"
                  value={untilAt}
                  disabled={busy || !command}
                  onChange={(e) => setUntilAt(e.target.value)}
                />
              </div>
              <button
                className="primary"
                disabled={busy || !command || !toName.trim() || !scopeText.trim()}
                title={command ? undefined : t('pb.trigger.needCrisisManager')}
                onClick={() => void addDelegation()}
              >
                {t('pb.recalls.delegate')}
              </button>
            </div>

            {delegations.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('pb.recalls.from')}</th>
                    <th>{t('pb.recalls.to')}</th>
                    <th>{t('pb.recalls.scope')}</th>
                    <th>{t('pb.recalls.since')}</th>
                    <th>{t('pb.recalls.until')}</th>
                    <th>{t('common.notes')}</th>
                  </tr>
                </thead>
                <tbody>
                  {delegations.map((d) => (
                    <tr key={d.id}>
                      <td>{d.from_name ?? '—'}</td>
                      <td>{d.to_name}</td>
                      <td>{d.scope}</td>
                      <td>{printStamp(d.since)}</td>
                      <td>{d.until_at ? printStamp(d.until_at) : '—'}</td>
                      <td>{d.note ?? '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        </>
      )}
    </>
  );
}
