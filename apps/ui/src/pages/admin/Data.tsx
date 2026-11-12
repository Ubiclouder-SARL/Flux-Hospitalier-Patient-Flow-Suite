/**
 * Exports and imports.
 *
 * The export half is a registry, not a list of links. The server says what
 * this account may pull and how many rows that means, so an operator can
 * see the size of what they are about to hand over before they hand it
 * over — and so a dataset whose query went stale shows up here with an
 * error instead of quietly exporting nothing at some later date when
 * someone needed it.
 *
 * The import half is deliberately louder than the export half. Every
 * import runs as a dry run first and shows its per-line report; the Apply
 * button only unlocks at zero rejects. That is not caution for its own
 * sake: a registry with half its rows in place is worse than an empty one,
 * because the ward starts trusting a list that is missing things.
 *
 * Import is also much narrower than export on purpose. Stays, turnovers and
 * meal orders are records of what happened, written by the modules that
 * watched them happen. Letting a CSV rewrite history would make every
 * downstream report a guess.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { ExportButton } from '../../components/ExportButton';
import { Icon } from '../../components/Icon';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { ExportDataset, ImportReport } from '../../types';

const GROUP_ORDER = ['referentiel', 'activite', 'comptes', 'plan_blanc'] as const;

export function DataTab() {
  const { t } = useTranslation();
  const [datasets, setDatasets] = useState<ExportDataset[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(async () => {
    setError(null);
    try {
      setDatasets(await api.data.registry());
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const grouped = useMemo(() => {
    const byGroup = new Map<string, ExportDataset[]>();
    for (const d of datasets ?? []) {
      const list = byGroup.get(d.group) ?? [];
      list.push(d);
      byGroup.set(d.group, list);
    }
    // Known groups first in their declared order; anything the server adds
    // later still shows rather than vanishing into a filter.
    const known: string[] = [...GROUP_ORDER];
    const keys = [
      ...known.filter((g) => byGroup.has(g)),
      ...[...byGroup.keys()].filter((g) => !known.includes(g)),
    ];
    return keys.map((g) => [g, byGroup.get(g) ?? []] as const);
  }, [datasets]);

  const importable = useMemo(
    () => (datasets ?? []).filter((d) => d.importable),
    [datasets],
  );
  const broken = useMemo(() => (datasets ?? []).filter((d) => d.error), [datasets]);

  const stats = datasets
    ? [
        { value: datasets.length, label: t('admin.data.datasets') },
        { value: importable.length, label: t('admin.data.importable') },
        {
          value: datasets.reduce((n, d) => n + (d.count ?? 0), 0),
          label: t('admin.data.rows'),
        },
      ]
    : [];

  return (
    <>
      <p className="muted">{t('admin.data.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      {datasets && <SummaryStrip stats={stats} />}

      {broken.length > 0 && (
        <div className="card warn-card">
          <h2>{t('admin.data.brokenTitle')}</h2>
          <p className="muted">{t('admin.data.brokenIntro')}</p>
          <ul className="issue-list">
            {broken.map((d) => (
              <li key={d.name}>
                <code>{d.name}</code> — {d.error}
              </li>
            ))}
          </ul>
        </div>
      )}

      {grouped.map(([group, list]) => (
        <div className="card" key={group}>
          <h2>{t(`admin.data.groups.${group}`, group)}</h2>
          <table>
            <thead>
              <tr>
                <th>{t('admin.data.col.dataset')}</th>
                <th>{t('admin.data.col.rows')}</th>
                <th>{t('admin.data.col.scope')}</th>
                <th aria-label={t('admin.data.col.actions')} />
              </tr>
            </thead>
            <tbody>
              {list.map((d) => (
                <tr key={d.name} className={d.error ? 'row-broken' : undefined}>
                  <td>
                    <code>{d.name}</code>{' '}
                    {d.admin && <span className="badge warn">{t('admin.data.adminOnly')}</span>}
                  </td>
                  <td>
                    {d.error ? (
                      <span className="error-text" title={d.error}>
                        —
                      </span>
                    ) : (
                      d.count?.toLocaleString()
                    )}
                  </td>
                  <td className="muted">
                    {d.scoped ? t('admin.data.scoped') : t('admin.data.hospitalWide')}
                  </td>
                  <td style={{ textAlign: 'right' }}>
                    <ExportButton dataset={d.name} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ))}

      <ImportPanel
        datasets={importable}
        onDone={(msg) => {
          setNote(msg);
          void load();
        }}
      />
    </>
  );
}

/**
 * The import side.
 *
 * Two steps, and the second one cannot be reached without the first: pick
 * a dataset, hand over a file, read the dry-run report, then apply. The
 * Apply button is disabled while `rejected > 0` rather than merely warned
 * about, because the person who clicks through a warning at 02:00 is not
 * the person who designed the button.
 */
function ImportPanel({
  datasets,
  onDone,
}: {
  datasets: ExportDataset[];
  onDone: (msg: string) => void;
}) {
  const { t } = useTranslation();
  const [dataset, setDataset] = useState('');
  const [csv, setCsv] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [report, setReport] = useState<ImportReport | null>(null);
  const fileRef = useRef<HTMLInputElement>(null);

  const canRun = !!dataset && csv.trim().length > 0 && !busy;
  // Applying requires a dry run that came back clean. Requiring the report,
  // rather than just a clean file, is what stops the button being pressed
  // before anyone has read what would happen — and once the write has
  // landed, `dry_run` flips to false and the button locks itself.
  const canApply = canRun && !!report && report.dry_run && report.rejected === 0;

  async function preview() {
    setBusy(true);
    setError(null);
    setReport(null);
    try {
      setReport(await api.data.importCsv(dataset, csv, true));
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function apply() {
    setBusy(true);
    setError(null);
    try {
      const r = await api.data.importCsv(dataset, csv, false);
      setReport(r);
      if (r.applied) {
        onDone(t('admin.data.applied', { dataset, created: r.created, updated: r.updated }));
        setCsv('');
        setReport(null);
      }
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  function readFile(file: File) {
    const reader = new FileReader();
    reader.onload = () => {
      setCsv(String(reader.result ?? ''));
      setReport(null);
      setError(null);
    };
    reader.onerror = () => setError(t('admin.data.readFailed'));
    reader.readAsText(file, 'utf-8');
  }

  if (datasets.length === 0) return null;

  return (
    <div className="card">
      <h2>{t('admin.data.importTitle')}</h2>
      <p className="muted">{t('admin.data.importIntro')}</p>
      {error && <p className="error-text">{error}</p>}

      <div className="form-grid">
        <label>
          <span>{t('admin.data.col.dataset')}</span>
          <select
            value={dataset}
            onChange={(e) => {
              setDataset(e.target.value);
              setReport(null);
            }}
          >
            <option value="">{t('admin.data.pickDataset')}</option>
            {datasets.map((d) => (
              <option key={d.name} value={d.name}>
                {d.name}
              </option>
            ))}
          </select>
        </label>

        <label>
          <span>{t('admin.data.file')}</span>
          <input
            ref={fileRef}
            type="file"
            accept=".csv,text/csv"
            onChange={(e) => {
              const f = e.target.files?.[0];
              if (f) readFile(f);
            }}
          />
        </label>
      </div>

      <label className="csv-paste">
        <span>{t('admin.data.paste')}</span>
        <textarea
          rows={8}
          spellCheck={false}
          value={csv}
          onChange={(e) => {
            setCsv(e.target.value);
            setReport(null);
          }}
          placeholder={t('admin.data.pastePlaceholder')}
        />
      </label>

      <div className="import-actions">
        <button type="button" disabled={!canRun} onClick={preview}>
          <Icon name="search" size={13} />
          {t('admin.data.checkFirst')}
        </button>
        <button
          type="button"
          className="primary"
          disabled={!canApply}
          title={
            report && report.rejected > 0
              ? t('admin.data.fixBeforeApply', { count: report.rejected })
              : undefined
          }
          onClick={apply}
        >
          <Icon name="save" size={13} />
          {t('admin.data.apply')}
        </button>
      </div>

      {report && <ReportView report={report} />}
    </div>
  );
}

/**
 * The dry-run report.
 *
 * Every rejected line is shown with its reason. A summary count alone
 * sends someone back into the file hunting with Ctrl+F; the line number is
 * already known, so there is no reason to withhold it.
 */
function ReportView({ report }: { report: ImportReport }) {
  const { t } = useTranslation();
  const rejects = report.rows.filter((r) => !r.ok);
  const shown = rejects.slice(0, 50);

  return (
    <div className={`import-report ${report.rejected > 0 ? 'has-rejects' : 'clean'}`}>
      <p className={report.rejected > 0 ? 'error-text' : 'save-note'}>
        {report.dry_run
          ? t('admin.data.dryRunSummary', {
              count: report.total,
              total: report.total,
              created: report.created,
              updated: report.updated,
              rejected: report.rejected,
            })
          : t('admin.data.appliedSummary', {
              count: report.total,
              total: report.total,
              created: report.created,
              updated: report.updated,
              rejected: report.rejected,
            })}
      </p>

      {rejects.length > 0 && (
        <table>
          <thead>
            <tr>
              <th>{t('admin.data.col.line')}</th>
              <th>{t('admin.data.col.errors')}</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((r) => (
              <tr key={r.line} className="row-broken">
                <td>{r.line}</td>
                <td>{r.errors.join(' · ')}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      {rejects.length > shown.length && (
        <p className="muted">{t('admin.data.moreRejects', { count: rejects.length - shown.length })}</p>
      )}
    </div>
  );
}
