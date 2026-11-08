/**
 * The list of reasons a bed can be blocked for.
 *
 * A registry, not a configuration: nothing here changes how the engine
 * behaves, it changes what the ward can say. The technical half of a block —
 * the `kind` that decides whether the hygiene retention rule applies — is a
 * closed enum the modules drive, deliberately absent from this screen. An
 * administrator renaming `cleaning` would unlock a verrou that the hygiene
 * module laid and still believes it laid.
 *
 * Deletion is refused while anything still uses an entry, and that is the
 * whole design. A block that says why the bed was out has to keep saying it
 * in March; retiring the reason stops it being offered without rewriting
 * the history that leaned on it.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { BlockReason } from '../../types';

const LOCALES = ['fr', 'en', 'de'] as const;

/** The editor's working copy. Numbers stay strings so a half-typed field cannot become a zero. */
interface Draft {
  code: string;
  color: string;
  sort: string;
  active: boolean;
  labels: Record<string, string>;
}

const EMPTY: Draft = {
  code: '',
  color: '#b45309',
  sort: '',
  active: true,
  labels: { fr: '', en: '', de: '' },
};

function draftFrom(reason: BlockReason | null): Draft {
  if (!reason) return { ...EMPTY, labels: { fr: '', en: '', de: '' } };
  return {
    code: reason.code,
    color: reason.color,
    sort: String(reason.sort_order),
    active: reason.is_active,
    // A reason predating the label table still has a code; show it as the
    // French label rather than handing over an empty box whose save would
    // wipe what the row was displaying.
    labels: { fr: reason.code, en: '', de: '', ...(reason.labels ?? {}) },
  };
}

export function BlockReasonsTab() {
  const { t } = useTranslation();
  const [reasons, setReasons] = useState<BlockReason[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  /** `null` when closed, `''` when creating, otherwise the reason's id. */
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft>(EMPTY);

  const reload = useCallback(async () => {
    try {
      setReasons(await api.admin.blockReasons());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  function startAdd() {
    setDraft(EMPTY);
    setEditing('');
    setNote(null);
  }

  function startEdit(reason: BlockReason) {
    setDraft(draftFrom(reason));
    setEditing(reason.id);
    setNote(null);
  }

  async function save() {
    if (busy) return;
    const fr = draft.labels.fr.trim();
    if (!fr) {
      setError(t('admin.blockReasons.needLabel'));
      return;
    }
    setBusy(true);
    setError(null);
    const body = {
      code: draft.code.trim().toLowerCase(),
      color: draft.color,
      sort_order: draft.sort === '' ? 0 : Number(draft.sort),
      is_active: draft.active,
      labels: draft.labels,
    };
    try {
      if (editing) {
        // The code is deliberately not sent on an update. It is what the
        // blocks point at; changing it would either orphan them or silently
        // relabel a month of history.
        delete (body as Record<string, unknown>).code;
        await api.admin.updateBlockReason(editing, body);
        setNote(t('admin.blockReasons.saved'));
      } else {
        await api.admin.createBlockReason(body);
        setNote(t('admin.blockReasons.created'));
      }
      setEditing(null);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove(reason: BlockReason) {
    if (busy || !reason.deletable) return;
    if (!window.confirm(t('admin.structure.confirmDelete', { name: reason.labels.fr ?? reason.code })))
      return;
    setBusy(true);
    setError(null);
    try {
      await api.admin.deleteBlockReason(reason.id);
      if (editing === reason.id) setEditing(null);
      setNote(t('admin.blockReasons.saved'));
      await reload();
    } catch (e) {
      // The 409 is the rule the disabled button already applied, arriving
      // late because someone filed a block under this reason while the
      // screen was open.
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const stats = reasons
    ? [
        { value: reasons.length, label: t('admin.blockReasons.label') },
        { value: reasons.filter((r) => r.is_active).length, label: t('admin.blockReasons.active') },
        {
          value: reasons.filter((r) => !r.is_active).length,
          label: t('admin.blockReasons.retired'),
        },
      ]
    : [];

  return (
    <>
      <p className="muted">{t('admin.blockReasons.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      {reasons && <SummaryStrip stats={stats} />}

      <div className="card">
        <div className="row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
          <h2>{t('admin.tabs.blockReasons')}</h2>
          <button
            type="button"
            className="primary"
            disabled={busy || editing === ''}
            onClick={startAdd}
          >
            {t('admin.blockReasons.add')}
          </button>
        </div>

        {!reasons ? (
          <div className="empty">{t('common.loading')}</div>
        ) : reasons.length === 0 ? (
          <div className="empty">{t('common.noResults')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('admin.blockReasons.label')}</th>
                <th>{t('admin.blockReasons.code')}</th>
                <th>{t('admin.blockReasons.usage')}</th>
                <th>{t('admin.blockReasons.active')}</th>
              </tr>
            </thead>
            <tbody>
              {reasons.map((r) =>
                editing === r.id ? (
                  <tr key={r.id}>
                    <td colSpan={4}>
                      <ReasonEditor
                        draft={draft}
                        setDraft={setDraft}
                        busy={busy}
                        onSave={save}
                        onCancel={() => setEditing(null)}
                      />
                    </td>
                  </tr>
                ) : (
                  <tr key={r.id} className={r.is_active ? undefined : 'muted'}>
                    <td>
                      <span
                        aria-hidden
                        style={{
                          display: 'inline-block',
                          width: '0.75rem',
                          height: '0.75rem',
                          borderRadius: '50%',
                          background: r.color,
                          marginRight: '0.5rem',
                        }}
                      />
                      {r.labels?.fr || r.code}
                      {!r.is_active && (
                        <span className="muted"> ({t('admin.blockReasons.retired')})</span>
                      )}
                      <div style={{ marginTop: '0.15rem' }}>
                        <button
                          type="button"
                          className="ghost small"
                          disabled={busy}
                          onClick={() => startEdit(r)}
                        >
                          {t('common.edit')}
                        </button>
                      </div>
                    </td>
                    <td className="muted">{r.code}</td>
                    <td>
                      {r.usage > 0
                        ? t('admin.blockReasons.usedRecently', { count: r.usage })
                        : t('admin.blockReasons.unused')}
                    </td>
                    <td>
                      <button
                        type="button"
                        className="ghost small"
                        disabled={busy}
                        onClick={() => void remove(r)}
                        // The button is the rule stated early; the 409 is the
                        // same rule stated late. Both are shown because the
                        // list can go stale under an open screen.
                        title={
                          r.deletable
                            ? t('common.delete')
                            : t('admin.blockReasons.deleteBlocked', { count: r.usage })
                        }
                      >
                        {t('common.delete')}
                      </button>
                    </td>
                  </tr>
                ),
              )}
            </tbody>
          </table>
        )}

        {editing === '' && (
          <div style={{ marginTop: '1rem' }}>
            <ReasonEditor
              draft={draft}
              setDraft={setDraft}
              busy={busy}
              onSave={save}
              onCancel={() => setEditing(null)}
            />
          </div>
        )}
      </div>
    </>
  );
}

function ReasonEditor({
  draft,
  setDraft,
  busy,
  onSave,
  onCancel,
}: {
  draft: Draft;
  setDraft: (d: Draft) => void;
  busy: boolean;
  onSave: () => Promise<void>;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const creating = draft.code !== '' || !draft.labels.fr;
  return (
    <div className="grid-controls">
      <div>
        <label>{t('admin.blockReasons.code')}</label>
        <input
          value={draft.code}
          disabled={!creating}
          placeholder="water_damage"
          onChange={(e) => setDraft({ ...draft, code: e.target.value.toLowerCase() })}
        />
        {!creating && <p className="muted">{t('admin.structure.codeLocked')}</p>}
      </div>
      {LOCALES.map((loc) => (
        <div key={loc}>
          <label>{loc.toUpperCase()}</label>
          <input
            value={draft.labels[loc] ?? ''}
            onChange={(e) => setDraft({ ...draft, labels: { ...draft.labels, [loc]: e.target.value } })}
          />
        </div>
      ))}
      <div>
        <label>{t('admin.blockReasons.color')}</label>
        <input
          type="color"
          value={draft.color}
          onChange={(e) => setDraft({ ...draft, color: e.target.value })}
        />
      </div>
      <div>
        <label>{t('admin.blockReasons.sort')}</label>
        <input
          type="number"
          value={draft.sort}
          onChange={(e) => setDraft({ ...draft, sort: e.target.value })}
        />
      </div>
      <div>
        <label>{t('admin.blockReasons.active')}</label>
        <input
          type="checkbox"
          checked={draft.active}
          onChange={(e) => setDraft({ ...draft, active: e.target.checked })}
        />
      </div>
      <div className="row" style={{ gridColumn: '1 / -1', marginTop: '0.6rem' }}>
        <button className="primary" disabled={busy} onClick={() => void onSave()}>
          {t('common.save')}
        </button>
        <button className="ghost" disabled={busy} onClick={onCancel}>
          {t('common.cancel')}
        </button>
      </div>
    </div>
  );
}
