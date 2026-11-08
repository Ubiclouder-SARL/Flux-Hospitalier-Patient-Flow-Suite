/**
 * Printable documents.
 *
 * A ward prints things that are not screens: a sheet that goes on the
 * trolley with the patient, a menu that goes to the kitchen, a badge that
 * goes on a visitor. Those are documents, not screenshots, and the way to
 * get one is not to print the browser window and hope the sidebar does not
 * come out.
 *
 * So a document is a small declarative shape — a title, some fields, some
 * tables — rendered into a portal hung directly off `document.body`. That
 * placement is the whole trick: it makes the document a sibling of the
 * application rather than a descendant, which lets the stylesheet say
 * "print this and nothing else" without maintaining a list of every
 * component that might leak onto the page. A list like that is finished
 * the day someone adds a toolbar.
 *
 * When no document is loaded, an ordinary Ctrl+P still prints the current
 * screen with the chrome stripped, because people do that and the result
 * should not be garbage.
 */
import { ReactNode, useCallback, useEffect, useState } from 'react';
import { createPortal, flushSync } from 'react-dom';
import { useTranslation } from 'react-i18next';

export interface PrintField {
  label: string;
  value: string;
  /** Rendered larger and bolder. For the thing the sheet exists to say. */
  strong?: boolean;
}

export interface PrintTable {
  heading?: string;
  columns: string[];
  rows: string[][];
}

export interface PrintDoc {
  title: string;
  subtitle?: string;
  fields?: PrintField[];
  tables?: PrintTable[];
  notes?: string;
  /** A ruled line for a signature and a name beneath it. */
  signature?: string;
  /**
   * A badge is printed to be cut out and worn, not read on A4. Same
   * machinery, different page.
   */
  kind?: 'sheet' | 'badge';
  /**
   * Landscape. Worth asking for on a bed list, where the columns are the
   * point and portrait folds the last three onto page two.
   */
  landscape?: boolean;
}

// The print entry point is a module-level function rather than a React
// context on purpose. A context has to be consumed at every call site, and
// the failure mode of forgetting one is a print button that silently does
// nothing. This either works or the provider is missing and warns.
let active: ((doc: PrintDoc) => void) | null = null;

/**
 * The hospital's own timezone, set by the provider from the bootstrap.
 *
 * A printed sheet is read in the ward, hours from wherever it was
 * generated, and it has to say the time the ward understands. A work
 * order that reads "due 07:00" when the ward opens at 07:00 local and the
 * server wrote 07:00 UTC is a sheet that lies about being late.
 */
let hospitalZone: string | undefined;

/** A timestamp in the hospital's timezone, formatted for paper. */
export function printStamp(iso?: string | null): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return new Intl.DateTimeFormat(undefined, {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
    timeZone: hospitalZone,
  }).format(d);
}

/** A date only, for the columns that do not care about the hour. */
export function printDate(value?: string | null): string {
  if (!value) return '—';
  const d = new Date(value);
  if (Number.isNaN(d.getTime())) return '—';
  return new Intl.DateTimeFormat(undefined, {
    day: '2-digit',
    month: '2-digit',
    year: 'numeric',
    timeZone: hospitalZone,
  }).format(d);
}

/**
 * Print `doc` from anywhere, without threading a hook through the tree.
 *
 * The alternative is a context every screen must consume, and the failure
 * mode of that is a silent no-op button on any screen someone forgets to
 * wire. This either works or the provider is missing and nothing renders.
 */
export function printDocument(doc: PrintDoc) {
  if (!active) {
    // Loud rather than silent: a print button that does nothing is worse
    // than one that is not there, because it looks like the feature broke.
    console.warn('PrintProvider is not mounted; cannot print');
    return;
  }
  active(doc);
}

export function PrintProvider({
  hospitalName,
  timezone,
  children,
}: {
  hospitalName?: string;
  timezone?: string;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const [doc, setDoc] = useState<PrintDoc | null>(null);

  // Set in an effect rather than during render: a module-level write inside
  // the render body is the kind of thing that reads fine until concurrent
  // rendering makes two of them. By the time anyone can click a print
  // button this has run.
  useEffect(() => {
    hospitalZone = timezone;
  }, [timezone]);

  const print = useCallback((next: PrintDoc) => {
    // flushSync rather than a setTimeout(0) guess. The document has to be
    // in the DOM before the print dialog snapshots it, and a timeout is a
    // race that loses on a slow machine and wins in development.
    flushSync(() => setDoc(next));
    window.print();
  }, []);

  useEffect(() => {
    active = print;
    return () => {
      active = null;
    };
  }, [print]);

  // The document is torn down once the dialog closes. Leaving it mounted
  // would mean the next Ctrl+P, minutes later and on a different screen,
  // silently reprints whatever was last opened.
  useEffect(() => {
    if (!doc) return;
    document.documentElement.classList.add('has-print-doc');
    const clear = () => {
      document.documentElement.classList.remove('has-print-doc');
      setDoc(null);
    };
    window.addEventListener('afterprint', clear);
    return () => {
      window.removeEventListener('afterprint', clear);
      document.documentElement.classList.remove('has-print-doc');
    };
  }, [doc]);

  const stamp = printStamp();

  return (
    <>
      {children}
      {doc
        ? createPortal(
            <div className={`print-area print-${doc.kind ?? 'sheet'}${doc.landscape ? ' print-landscape' : ''}`}>
              <header className="print-head">
                <div className="print-hospital">{hospitalName ?? ''}</div>
                <div className="print-titles">
                  <h1>{doc.title}</h1>
                  {doc.subtitle && <p className="print-subtitle">{doc.subtitle}</p>}
                </div>
                <div className="print-stamp">{stamp}</div>
              </header>

              {doc.fields && doc.fields.length > 0 && (
                <dl className="print-fields">
                  {doc.fields.map((f, i) => (
                    <div key={i} className={`print-field${f.strong ? ' strong' : ''}`}>
                      <dt>{f.label}</dt>
                      <dd>{f.value}</dd>
                    </div>
                  ))}
                </dl>
              )}

              {doc.tables?.map((tb, i) => (
                <section key={i} className="print-table-wrap">
                  {tb.heading && <h2 className="print-heading">{tb.heading}</h2>}
                  <table className="print-table">
                    <thead>
                      <tr>
                        {tb.columns.map((c, j) => (
                          <th key={j}>{c}</th>
                        ))}
                      </tr>
                    </thead>
                    <tbody>
                      {tb.rows.map((r, j) => (
                        <tr key={j}>
                          {r.map((cell, k) => (
                            <td key={k}>{cell}</td>
                          ))}
                        </tr>
                      ))}
                    </tbody>
                  </table>
                  {tb.rows.length === 0 && <p className="print-empty">{t('print.empty', 'Aucune ligne')}</p>}
                </section>
              ))}

              {doc.notes && (
                <section className="print-notes">
                  <h2 className="print-heading">{t('print.notes', 'Notes')}</h2>
                  <div className="print-notes-body">{doc.notes}</div>
                </section>
              )}

              {doc.signature && (
                <div className="print-signature">
                  <span className="print-signature-line" />
                  <span className="print-signature-label">{doc.signature}</span>
                </div>
              )}
            </div>,
            document.body,
          )
        : null}
    </>
  );
}

/**
 * A button that prints a document built at click time.
 *
 * The doc is a callback rather than a value so it is assembled from
 * whatever the screen is currently showing, after any filter the operator
 * has applied, rather than from whatever was captured at render.
 */
export function PrintButton({
  doc,
  label,
  className,
}: {
  doc: () => PrintDoc;
  label?: string;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <button
      type="button"
      className={`print-button ${className ?? ''}`.trim()}
      onClick={() => printDocument(doc())}
    >
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
        <path d="M6 9V3h12v6" />
        <path d="M6 18H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2" />
        <rect x="6" y="14" width="12" height="8" />
      </svg>
      {label ?? t('print.button', 'Imprimer')}
    </button>
  );
}
