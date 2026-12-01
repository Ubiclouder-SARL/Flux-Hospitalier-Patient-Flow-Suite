/**
 * Recoupement — giving the victims their names back.
 *
 * After the surge, the people admitted under a PB code get their real identity
 * restored here. One person proposes it — usually whoever found the papers —
 * and a *different* person approves it. Nothing changes on the patient record
 * until that approval lands, and when it does the `nom de naissance` keeps the
 * PB code forever: it is the thread that ties the reconciled person back to
 * their crisis record, and the procedure is explicit that it never changes.
 *
 * The split between proposing and approving is the whole design. The person
 * who found a wallet is not the person who signs a permanent identity change;
 * making them the same person is how a wrong name gets into a record with no
 * second look. The server enforces that split; the screen just makes both
 * halves easy to do.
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
import type {
  Bootstrap,
  CurrentUser,
  ModuleView,
  PbCorrection,
} from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

const SEXES = ['female', 'male', 'other'] as const;

export function PbRecoupementPage({ boot, user, module }: Props) {
  const { t } = useTranslation();
  const picker = usePbActivations();
  const [corrections, setCorrections] = useState<PbCorrection[]>([]);
  const [pool, setPool] = useState<{ patient_id: string; pb_code: string }[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [notes, setNotes] = useState<Record<string, string>>({});

  const [patient, setPatient] = useState('');
  const [firstName, setFirstName] = useState('');
  const [lastName, setLastName] = useState('');
  const [sex, setSex] = useState('');
  const [birthDate, setBirthDate] = useState('');

  const canApprove = user.role === 'admin' || module.granted_role === 'recoupement_officer';

  const load = useCallback(async () => {
    try {
      const [c, dir] = await Promise.all([
        picker.activeId ? api.planblanc.corrections(picker.activeId) : Promise.resolve([]),
        // Only fetch the pool the first time; afterwards it is already in state.
        pool.length ? Promise.resolve(null) : api.planblanc.victimDirectory(),
      ]);
      setCorrections(c);
      if (dir) setPool(dir.pb_pool);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [picker.activeId, pool]);

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [picker.activeId]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['planblanc.']), () => void load());

  async function propose() {
    if (!picker.activeId || !patient || !firstName.trim() || !lastName.trim()) return;
    setBusy(true);
    try {
      await api.planblanc.proposeCorrection(picker.activeId, {
        patient_id: patient,
        first_name: firstName,
        last_name: lastName,
        sex: sex || null,
        birth_date: birthDate || null,
      });
      setNotice(t('pb.recoupement.proposedNotice'));
      setPatient('');
      setFirstName('');
      setLastName('');
      setSex('');
      setBirthDate('');
      await load();
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function decide(c: PbCorrection, decision: 'approve' | 'refuse') {
    if (!picker.activeId) return;
    setBusy(true);
    try {
      const note = notes[c.id] || null;
      if (decision === 'approve') {
        await api.planblanc.approveCorrection(picker.activeId, c.id, note);
      } else {
        await api.planblanc.refuseCorrection(picker.activeId, c.id, note);
      }
      await load();
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  const pending = corrections.filter((c) => c.status === 'pending').length;

  return (
    <>
      <div className="page-head">
        <h1>{t('pb.recoupement.title')}</h1>
        <div className="controls">
          <ExportButton dataset="pb_corrections" />
          <PrintButton
            doc={() => ({
              title: t('print.pb.recoupement.title'),
              landscape: true,
              tables: [
                {
                  columns: [
                    t('pb.recoupement.pbCode'),
                    t('pb.recoupement.firstName'),
                    t('pb.recoupement.lastName'),
                    t('pb.recoupement.status'),
                    t('pb.recoupement.requestedBy'),
                    t('pb.recoupement.approvedBy'),
                  ],
                  rows: corrections.map((c) => [
                    c.pb_code ?? '—',
                    c.proposed_first_name,
                    c.proposed_last_name,
                    t(`pb.decision.${c.status}`),
                    c.requested_by_name ?? '—',
                    c.approved_by_name ?? '—',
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
      {notice && <p className="ok-text">{notice}</p>}

      {!picker.activeId ? (
        <div className="card">
          <div className="empty">{t('pb.triage.noActivation')}</div>
        </div>
      ) : (
        <>
          <div className="card">
            <h2>{t('pb.recoupement.propose')}</h2>
            <p className="muted">{t('pb.recoupement.proposeHint')}</p>
            <div className="filter-bar">
              <div className="filter-group">
                <label htmlFor="pb-rc-patient">{t('pb.recoupement.victim')}</label>
                <select
                  id="pb-rc-patient"
                  value={patient}
                  disabled={busy}
                  onChange={(e) => setPatient(e.target.value)}
                >
                  <option value="">—</option>
                  {pool.map((p) => (
                    <option key={p.patient_id} value={p.patient_id}>
                      {p.pb_code}
                    </option>
                  ))}
                </select>
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rc-first">{t('pb.recoupement.firstName')}</label>
                <input
                  id="pb-rc-first"
                  type="text"
                  value={firstName}
                  disabled={busy}
                  onChange={(e) => setFirstName(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rc-last">{t('pb.recoupement.lastName')}</label>
                <input
                  id="pb-rc-last"
                  type="text"
                  value={lastName}
                  disabled={busy}
                  onChange={(e) => setLastName(e.target.value)}
                />
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rc-sex">{t('common.sex')}</label>
                <select
                  id="pb-rc-sex"
                  value={sex}
                  disabled={busy}
                  onChange={(e) => setSex(e.target.value)}
                >
                  <option value="">—</option>
                  {SEXES.map((s) => (
                    <option key={s} value={s}>
                      {t(`common.sexValue.${s}`)}
                    </option>
                  ))}
                </select>
              </div>
              <div className="filter-group">
                <label htmlFor="pb-rc-birth">{t('pb.recoupement.birthDate')}</label>
                <input
                  id="pb-rc-birth"
                  type="date"
                  value={birthDate}
                  disabled={busy}
                  onChange={(e) => setBirthDate(e.target.value)}
                />
              </div>
              <button
                className="primary"
                disabled={busy || !patient || !firstName.trim() || !lastName.trim()}
                onClick={() => void propose()}
              >
                {t('pb.recoupement.proposeButton')}
              </button>
            </div>
          </div>

          <div className="card">
            <h2>
              {t('pb.recoupement.list')}{' '}
              {pending > 0 && <span className="pb-badge pb-badge-pending">{pending}</span>}
            </h2>
            {corrections.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('pb.recoupement.pbCode')}</th>
                    <th>{t('pb.recoupement.firstName')}</th>
                    <th>{t('pb.recoupement.lastName')}</th>
                    <th>{t('pb.recoupement.status')}</th>
                    <th>{t('pb.recoupement.requestedBy')}</th>
                    <th>{t('pb.recoupement.decide')}</th>
                  </tr>
                </thead>
                <tbody>
                  {corrections.map((c) => (
                    <tr key={c.id} className={c.status === 'pending' ? 'pb-pending' : undefined}>
                      <td>{c.pb_code ?? '—'}</td>
                      <td>{c.proposed_first_name}</td>
                      <td>{c.proposed_last_name}</td>
                      <td>
                        <span className={`pb-badge pb-badge-${c.status}`}>
                          {t(`pb.decision.${c.status}`)}
                        </span>
                      </td>
                      <td>{c.requested_by_name ?? '—'}</td>
                      <td>
                        {c.status === 'pending' ? (
                          <div className="pb-decision">
                            <input
                              type="text"
                              placeholder={t('pb.supervision.notePlaceholder')}
                              value={notes[c.id] ?? ''}
                              disabled={busy || !canApprove}
                              aria-label={`${t('common.notes')} ${c.pb_code ?? ''}`}
                              onChange={(e) => setNotes((n) => ({ ...n, [c.id]: e.target.value }))}
                            />
                            <button
                              className="primary"
                              disabled={busy || !canApprove}
                              onClick={() => void decide(c, 'approve')}
                            >
                              {t('common.approve')}
                            </button>
                            <button
                              className="ghost danger"
                              disabled={busy || !canApprove}
                              onClick={() => void decide(c, 'refuse')}
                            >
                              {t('common.refuse')}
                            </button>
                          </div>
                        ) : (
                          <span className="muted">
                            {c.approved_by_name ?? '—'}
                            {c.approved_at ? ` · ${printStamp(c.approved_at)}` : ''}
                          </span>
                        )}
                      </td>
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