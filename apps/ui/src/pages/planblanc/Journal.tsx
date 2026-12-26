/**
 * Journal — the narrative of the crisis.
 *
 * Narrative only, and that is a rule rather than a style preference. Every
 * state fact about the surge — how many beds are open, which wards made
 * what promise, who has been called — derives from the activation, bed and
 * target tables and is shown on those screens. This page holds the things
 * that cannot be derived: what was decided, by whom, and why it was done
 * that way rather than another.
 *
 * The reason the split is hard is drift. A log that also carried state
 * would be a second source of truth about the crisis, and the two would
 * disagree the moment anyone edited either — and the disagreement would be
 * discovered at the worst possible time, by two people reading different
 * numbers out loud.
 *
 * Anyone in the module can write. During a crisis the person who knows
 * something is rarely the person with the authority to post it.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { useLive } from '../../hooks/useLive';
import { liveMatcher } from '../../modules';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { ExportButton } from '../../components/ExportButton';
import type { Bootstrap, CurrentUser, ModuleView, PbActivation, PbJournalEntry } from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

export function PbJournalPage({ boot }: Props) {
  const { t } = useTranslation();
  const [activations, setActivations] = useState<PbActivation[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const [entries, setEntries] = useState<PbJournalEntry[]>([]);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
      setEntries([]);
      return;
    }
    (async () => {
      try {
        setEntries(await api.planblanc.journal(activeId, 500));
        setError(null);
      } catch (e) {
        setError(String(e));
      }
    })();
  }, [activeId]);

  useLive(liveMatcher(boot, 'plan-blanc', () => void load(), ['journal.']), () => void load());

  async function post() {
    if (!activeId || !text.trim()) return;
    setBusy(true);
    try {
      const entry = await api.planblanc.addJournal(activeId, text);
      setEntries((prev) => [entry, ...prev]);
      setText('');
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
        <h1>{t('pb.journal.title')}</h1>
        <div className="controls">
          <PrintButton
            doc={() => ({
              title: t('print.pb.journal.title'),
              subtitle: activation
                ? `${t(`pb.status.${activation.status}`)} · ${activation.trigger_reason}`
                : undefined,
              tables: [
                {
                  columns: [
                    t('pb.journal.at'),
                    t('pb.journal.by'),
                    t('pb.journal.entry'),
                  ],
                  rows: [...entries]
                    .reverse()
                    .map((e) => [printStamp(e.entry_at), e.written_by_name ?? '—', e.text]),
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
        actions={<ExportButton dataset="pb_journal" />}
      >
        <div className="filter-group pb-activation-picker">
          <label htmlFor="pb-jrn-act">{t('pb.capacity.activation')}</label>
          <select id="pb-jrn-act" value={activeId} onChange={(e) => setActiveId(e.target.value)}>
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

      {!activeId ? (
        <div className="card">
          <div className="empty">{t('pb.journal.none')}</div>
        </div>
      ) : (
        <>
          <div className="card">
            <h2>{t('pb.journal.write')}</h2>
            <div className="filter-group">
              <label htmlFor="pb-jrn-text">{t('pb.journal.entry')}</label>
              <textarea
                id="pb-jrn-text"
                rows={3}
                value={text}
                disabled={busy}
                placeholder={t('pb.journal.placeholder')}
                onChange={(e) => setText(e.target.value)}
              />
            </div>
            <button
              className="primary"
              disabled={busy || !text.trim()}
              onClick={() => void post()}
            >
              {t('pb.journal.post')}
            </button>
          </div>

          <div className="card">
            <h2>{t('pb.journal.log')}</h2>
            {entries.length === 0 ? (
              <div className="empty">{t('common.noResults')}</div>
            ) : (
              <table>
                <thead>
                  <tr>
                    <th>{t('pb.journal.at')}</th>
                    <th>{t('pb.journal.by')}</th>
                    <th>{t('pb.journal.entry')}</th>
                  </tr>
                </thead>
                <tbody>
                  {entries.map((e) => (
                    <tr key={e.id}>
                      <td>{printStamp(e.entry_at)}</td>
                      <td>{e.written_by_name ?? '—'}</td>
                      <td style={{ whiteSpace: 'pre-wrap' }}>{e.text}</td>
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
