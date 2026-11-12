/**
 * Bed blocks, from the ward.
 *
 * This is not the admin form moved. The admin form could place a block and
 * could not see one: someone taking a bed out of circulation had no way to
 * tell that it was already out, and no way to put it back early. A bed
 * freed at eight in the morning should not stay blocked until eighteen
 * because the person who placed it went home.
 *
 * So the page lists what is blocked, who said so and until when, and lets
 * the same hands that blocked it unblock it. What stays in Administration is
 * the vocabulary — the list of reasons a block can be filed under — because
 * that is shared across every ward and a report has to group on it.
 *
 * The two halves of a block are deliberately separate. `kind` is technical:
 * it decides whether the hygiene retention rule applies to the bed, and the
 * hygiene and materiel modules lay verrous by it. The reason is the human
 * half. The operator picks a reason and gets a kind defaulted from it; the
 * kind stays visible because it is the one that changes what the system
 * does, and hiding it would be hiding the consequence.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../api';
import { useLive } from '../hooks/useLive';
import { liveMatcher } from '../modules';
import { useBedIndex } from '../hooks/useBedIndex';
import { foldQuery } from '../components/StayPicker';
import { FilterBar } from '../components/FilterBar';
import { ScopePicker, unitInScope, exportUnits } from '../components/ScopePicker';
import { ExportButton } from '../components/ExportButton';
import { SummaryStrip } from '../components/SummaryStrip';
import { inputToIso, zonedInputValue } from '../hospitalTime';
import type { BlockRow, Bootstrap } from '../types';

interface Props {
  boot: Bootstrap;
  user: { role: string };
}

const KINDS = ['maintenance', 'cleaning', 'out_of_service', 'buffer'] as const;

/**
 * A reason whose code is one of the technical kinds defaults the kind to it.
 * `water_damage` has no kind to inherit and leaves the choice alone rather
 * than guessing `out_of_service` and being wrong about the retention rule.
 */
function kindForReason(code: string | null): string | null {
  return code && (KINDS as readonly string[]).includes(code) ? code : null;
}

export function BlocksPage({ boot }: Props) {
  const { t, i18n } = useTranslation();
  const { all: allBeds } = useBedIndex();
  const tz = boot.hospital?.timezone;

  const [rows, setRows] = useState<BlockRow[]>([]);
  const [reasons, setReasons] = useState<{ id: string; code: string; color: string; label: string }[]>(
    [],
  );
  const [state, setState] = useState<'active' | 'upcoming' | 'all'>('active');
  const [scope, setScope] = useState('');
  const [query, setQuery] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  // The placement form.
  const [bedId, setBedId] = useState('');
  const [reasonCode, setReasonCode] = useState('');
  const [kind, setKind] = useState<string>('maintenance');
  const [starts, setStarts] = useState(() => zonedInputValue(tz));
  const [ends, setEnds] = useState('');
  const [reasonNote, setReasonNote] = useState('');
  const [busy, setBusy] = useState(false);

  const load = useCallback(async () => {
    try {
      setRows(await api.blocks.list({ state }));
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [state]);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    api.blocks
      .reasons()
      .then(setReasons)
      .catch((e) => setError(String(e)));
  }, []);

  // A block lifted on another terminal changes what this ward can use, so the
  // list keeps itself honest.
  useLive(liveMatcher(boot, 'lits', () => void load()), () => void load());

  const visible = useMemo(() => {
    const inScope = rows.filter((r) => unitInScope(scope, r.unit_id, boot));
    const q = foldQuery(query.trim());
    if (!q) return inScope;
    const words = q.split(/\s+/);
    return inScope.filter((r) => {
      const hay = foldQuery(
        `${r.bed_label} ${r.room_label} ${r.unit_name} ${r.reason_label ?? ''} ${r.reason_note ?? ''} ${r.created_by_name ?? ''}`,
      );
      return words.every((w) => hay.includes(w));
    });
  }, [rows, scope, query, boot]);

  const beds = useMemo(
    () =>
      allBeds()
        .filter(([_, info]) => unitInScope(scope, info.unitId, boot))
        .map(([id, info]) => ({ id, label: `${info.label} — ${info.unitName}` }))
        .sort((a, b) => a.label.localeCompare(b.label)),
    [allBeds, scope, boot],
  );

  function pickReason(code: string) {
    setReasonCode(code);
    // Only override the kind when the reason actually implies one; otherwise
    // whatever the operator set stays set, so changing a note does not
    // silently move the block back to `maintenance`.
    const implied = kindForReason(code || null);
    if (implied) setKind(implied);
  }

  async function place() {
    if (busy) return;
    if (!bedId) {
      setError(t('blocks.needBed'));
      return;
    }
    if (!reasonCode) {
      setError(t('blocks.needReason'));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.blocks.create({
        bed_id: bedId,
        kind,
        reason_code: reasonCode || null,
        reason: reasonNote.trim() || null,
        starts_at: inputToIso(starts, tz),
        ends_at: ends ? inputToIso(ends, tz) : null,
      });
      setNote(t('blocks.placed'));
      setBedId('');
      setReasonCode('');
      setReasonNote('');
      setEnds('');
      setStarts(zonedInputValue(tz));
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function lift(row: BlockRow) {
    if (busy) return;
    if (
      !window.confirm(
        `${t('blocks.liftConfirm', { bed: row.bed_label })}\n${t('blocks.liftHint')}`,
      )
    )
      return;
    setBusy(true);
    setError(null);
    try {
      await api.blocks.lift(row.id);
      setNote(t('blocks.lifted'));
      await load();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const when = (iso: string) =>
    new Intl.DateTimeFormat(i18n.language, {
      timeZone: tz || 'UTC',
      day: '2-digit',
      month: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hour12: false,
    }).format(new Date(iso));

  const stats = [
    { value: visible.length, label: t('blocks.showing') },
    { value: visible.filter((r) => !r.ends_at).length, label: t('blocks.openEnded') },
  ];

  return (
    <>
      <div className="page-head">
        <h1>{t('blocks.title')}</h1>
      </div>
      <p className="muted">{t('blocks.intro')}</p>

      <FilterBar
        onRefresh={() => void load()}
        actions={<ExportButton dataset="blocks" units={exportUnits(scope, boot)} />}
      >
        <ScopePicker boot={boot} value={scope} onChange={setScope} id="block-scope" />
        <div className="filter-group search-group">
          <label htmlFor="block-q">{t('common.search')}</label>
          <input
            id="block-q"
            type="search"
            value={query}
            placeholder={t('stayPicker.placeholder')}
            aria-label={t('stayPicker.searchAria')}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <div className="filter-group">
          <label htmlFor="block-state">{t('common.state')}</label>
          <select
            id="block-state"
            value={state}
            onChange={(e) => setState(e.target.value as 'active' | 'upcoming' | 'all')}
          >
            <option value="active">{t('blocks.tabActive')}</option>
            <option value="upcoming">{t('blocks.tabUpcoming')}</option>
            <option value="all">{t('blocks.tabAll')}</option>
          </select>
        </div>
      </FilterBar>

      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      <SummaryStrip stats={stats} />

      <div className="card">
        <h2>{t('blocks.place')}</h2>
        <div className="grid-controls">
          <div>
            <label htmlFor="block-bed">{t('blocks.bed')}</label>
            <select id="block-bed" value={bedId} onChange={(e) => setBedId(e.target.value)}>
              <option value="">{t('blocks.pickBed')}</option>
              {beds.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.label}
                </option>
              ))}
            </select>
          </div>
          <div>
            <label htmlFor="block-reason">{t('blocks.reason')}</label>
            <select
              id="block-reason"
              value={reasonCode}
              onChange={(e) => pickReason(e.target.value)}
            >
              <option value="">{t('blocks.pickReason')}</option>
              {reasons.map((r) => (
                <option key={r.id} value={r.code}>
                  {r.label}
                </option>
              ))}
            </select>
            {reasons.length === 0 && <p className="muted">{t('blocks.noReason')}</p>}
          </div>
          <div>
            <label htmlFor="block-kind">{t('blocks.kind')}</label>
            <select id="block-kind" value={kind} onChange={(e) => setKind(e.target.value)}>
              {KINDS.map((k) => (
                <option key={k} value={k}>
                  {t(`blocks.kinds.${k}`)}
                </option>
              ))}
            </select>
            <p className="muted">{t('blocks.kindHint')}</p>
          </div>
          <div>
            <label htmlFor="block-starts">{t('blocks.startsAt')}</label>
            <input
              id="block-starts"
              type="datetime-local"
              value={starts}
              onChange={(e) => setStarts(e.target.value)}
            />
          </div>
          <div>
            <label htmlFor="block-ends">{t('blocks.until')}</label>
            <input
              id="block-ends"
              type="datetime-local"
              value={ends}
              onChange={(e) => setEnds(e.target.value)}
            />
            <p className="muted">{t('blocks.untilHint')}</p>
          </div>
          <div>
            <label htmlFor="block-note">{t('blocks.note')}</label>
            <input
              id="block-note"
              value={reasonNote}
              placeholder={t('blocks.notePlaceholder')}
              onChange={(e) => setReasonNote(e.target.value)}
            />
          </div>
        </div>
        <div className="row" style={{ marginTop: '0.8rem' }}>
          <button className="primary" disabled={busy || !bedId || !reasonCode} onClick={() => void place()}>
            {t('blocks.place')}
          </button>
        </div>
      </div>

      <div className="card">
        {visible.length === 0 ? (
          <div className="empty">
            {state === 'active'
              ? t('blocks.emptyActive')
              : state === 'upcoming'
                ? t('blocks.emptyUpcoming')
                : t('blocks.empty')}
          </div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('blocks.bed')}</th>
                <th>{t('blocks.reason')}</th>
                <th>{t('blocks.kind')}</th>
                <th>{t('blocks.starts')}</th>
                <th>{t('blocks.ends')}</th>
                <th>{t('blocks.placedBy')}</th>
                <th>{t('common.actions')}</th>
              </tr>
            </thead>
            <tbody>
              {visible.map((r) => (
                <tr key={r.id}>
                  <td>
                    {r.bed_label}
                    <div className="muted">
                      {r.room_label} · {r.unit_name}
                    </div>
                  </td>
                  <td>
                    {r.reason_label ?? '—'}
                    {r.reason_note && <div className="muted">{r.reason_note}</div>}
                  </td>
                  <td className="muted">{t(`blocks.kinds.${r.kind}`)}</td>
                  <td className="muted">{when(r.starts_at)}</td>
                  <td className="muted">{r.ends_at ? when(r.ends_at) : t('blocks.openEnded')}</td>
                  <td className="muted">{r.created_by_name ?? '—'}</td>
                  <td>
                    <button
                      type="button"
                      className="ghost small"
                      disabled={busy || !r.can_lift}
                      onClick={() => void lift(r)}
                      // The disabled button is the permission stated early;
                      // the 403 is the same rule stated late.
                      title={r.can_lift ? t('blocks.lift') : t('blocks.cannotLift')}
                    >
                      {t('blocks.lift')}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}
