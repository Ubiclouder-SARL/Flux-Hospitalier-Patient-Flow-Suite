/**
 * A button that pulls one export dataset and saves it as a CSV.
 *
 * It cannot be a plain `<a href="/api/export/patients">`. An anchor sends
 * no `authorization` header, so the request arrives anonymous and comes
 * back 401 — and a 401 on a link looks like a broken link, not like a
 * missing credential, so the operator tries again and again. The bytes are
 * fetched with the bearer token and handed to the DOM as an object URL,
 * the same way `photoBlobUrl` has to work.
 *
 * The `unit` prop matters more than it looks. The export is scoped to what
 * the caller may see, which is wider than what the screen is showing: a
 * coordinator filtering the board to one ward expects the CSV to hold that
 * ward, not every ward they have a right to. Passing the screen's current
 * unit filter is what keeps the file and the screen telling the same story.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import { Icon } from './Icon';

interface Props {
  /** The dataset name, as it appears in `GET /api/export`. */
  dataset: string;
  label?: string;
  /**
   * Narrow to these units, mirroring the screen's own scope. Use
   * `exportUnits(scope, boot)` to derive it, which yields `undefined` for
   * an unfiltered screen.
   */
  units?: string[];
  className?: string;
}

export function ExportButton({ dataset, label, units, className }: Props) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run() {
    setBusy(true);
    setError(null);
    try {
      const blob = await api.data.exportBlobUrl(dataset, units);
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = fileName(dataset);
      document.body.appendChild(a);
      a.click();
      a.remove();
      // The URL keeps the blob alive in memory until revoked; leaving it
      // would leak one copy of every export for the life of the tab.
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <button
        type="button"
        className={`export-button ${className ?? ''}`.trim()}
        disabled={busy}
        onClick={run}
      >
        <Icon name={busy ? 'rotate' : 'download'} size={13} className={busy ? 'spin' : undefined} />
        {label ?? t('common.export')}
      </button>
      {error && <span className="error-text">{error}</span>}
    </>
  );
}

/** `patients-20261112-1432.csv`, matching the server's own convention.
 *
 * Built here rather than read off `Content-Disposition` because that header
 * is not exposed across the origin boundary in every deployment, and a
 * download that arrives as `download.csv` tells nobody which dataset it
 * came from once three of them are on the same desktop.
 */
function fileName(dataset: string): string {
  const d = new Date();
  const p = (n: number) => String(n).padStart(2, '0');
  return `${dataset}-${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(
    d.getHours(),
  )}${p(d.getMinutes())}.csv`;
}
