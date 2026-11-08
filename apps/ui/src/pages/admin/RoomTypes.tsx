/**
 * The list of room types.
 *
 * Same shape as the block reasons — codes with three labels, retired rather
 * than deleted — with one thing the other registry does not have: each type
 * carries the bed counts it admits. That is what stops the type being
 * decoration. A room labelled « chambre simple » holding three beds is a
 * sign that the label means nothing, so the server refuses the combination
 * rather than storing it and letting the ward work out which of the two
 * contradictory facts to believe.
 *
 * The type does not decide capacity — `capacity` does, and it is what the
 * placement engine checks. The type says how the room is arranged and what
 * privacy it offers, which a bare number cannot express, and it nudges the
 * comfort grade accordingly.
 */
import { useCallback, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api, ApiError } from '../../api';
import { SummaryStrip } from '../../components/SummaryStrip';
import type { RoomType } from '../../types';

const LOCALES = ['fr', 'en', 'de'] as const;

interface Draft {
  code: string;
  minBeds: string;
  maxBeds: string;
  gradeDelta: string;
  color: string;
  sort: string;
  active: boolean;
  labels: Record<string, string>;
}

const EMPTY: Draft = {
  code: '',
  minBeds: '1',
  maxBeds: '1',
  gradeDelta: '0',
  color: '#0f766e',
  sort: '',
  active: true,
  labels: { fr: '', en: '', de: '' },
};

function draftFrom(type: RoomType | null): Draft {
  if (!type) return { ...EMPTY, labels: { fr: '', en: '', de: '' } };
  return {
    code: type.code,
    minBeds: String(type.min_beds),
    maxBeds: String(type.max_beds),
    gradeDelta: String(type.grade_delta),
    color: type.color,
    sort: String(type.sort_order),
    active: type.is_active,
    labels: { fr: type.code, en: '', de: '', ...(type.labels ?? {}) },
  };
}

export function RoomTypesTab() {
  const { t } = useTranslation();
  const [types, setTypes] = useState<RoomType[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const [draft, setDraft] = useState<Draft>(EMPTY);

  const reload = useCallback(async () => {
    try {
      setTypes(await api.admin.roomTypes());
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload]);

  const min = Number(draft.minBeds);
  const max = Number(draft.maxBeds);
  const rangeBad = !(min >= 1 && max >= min);

  async function save() {
    if (busy) return;
    if (!draft.labels.fr.trim()) {
      setError(t('admin.blockReasons.needLabel'));
      return;
    }
    if (rangeBad) {
      setError(t('admin.roomTypes.rangeBad'));
      return;
    }
    setBusy(true);
    setError(null);
    const body = {
      code: draft.code.trim().toLowerCase(),
      min_beds: min,
      max_beds: max,
      grade_delta: Number(draft.gradeDelta) || 0,
      color: draft.color,
      sort_order: draft.sort === '' ? 0 : Number(draft.sort),
      is_active: draft.active,
      labels: draft.labels,
    };
    try {
      if (editing) {
        delete (body as Record<string, unknown>).code;
        await api.admin.updateRoomType(editing, body);
        setNote(t('admin.roomTypes.saved'));
      } else {
        await api.admin.createRoomType(body);
        setNote(t('admin.roomTypes.created'));
      }
      setEditing(null);
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  async function remove(type: RoomType) {
    if (busy || !type.deletable) return;
    if (!window.confirm(t('admin.structure.confirmDelete', { name: type.labels.fr ?? type.code })))
      return;
    setBusy(true);
    setError(null);
    try {
      await api.admin.deleteRoomType(type.id);
      if (editing === type.id) setEditing(null);
      setNote(t('admin.roomTypes.saved'));
      await reload();
    } catch (e) {
      setError(e instanceof ApiError ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  const stats = types
    ? [
        { value: types.length, label: t('admin.roomTypes.label') },
        { value: types.filter((x) => x.is_active).length, label: t('admin.roomTypes.active') },
        { value: types.reduce((n, x) => n + x.rooms_using, 0), label: t('admin.structure.rooms') },
      ]
    : [];

  return (
    <>
      <p className="muted">{t('admin.roomTypes.intro')}</p>
      {error && <p className="error-text">{error}</p>}
      {note && <p className="save-note">{note}</p>}

      {types && <SummaryStrip stats={stats} />}

      <div className="card">
        <div className="row" style={{ justifyContent: 'space-between', flexWrap: 'wrap' }}>
          <h2>{t('admin.tabs.roomTypes')}</h2>
          <button
            type="button"
            className="primary"
            disabled={busy || editing === ''}
            onClick={() => {
              setDraft(EMPTY);
              setEditing('');
              setNote(null);
            }}
          >
            {t('admin.roomTypes.add')}
          </button>
        </div>

        {!types ? (
          <div className="empty">{t('common.loading')}</div>
        ) : types.length === 0 ? (
          <div className="empty">{t('common.noResults')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('admin.roomTypes.label')}</th>
                <th>{t('admin.roomTypes.code')}</th>
                <th>{t('admin.roomTypes.minBeds')}</th>
                <th>{t('admin.roomTypes.maxBeds')}</th>
                <th>{t('admin.roomTypes.gradeDelta')}</th>
                <th>{t('admin.structure.rooms')}</th>
              </tr>
            </thead>
            <tbody>
              {types.map((x) =>
                editing === x.id ? (
                  <tr key={x.id}>
                    <td colSpan={6}>
                      <TypeEditor
                        draft={draft}
                        setDraft={setDraft}
                        busy={busy}
                        rangeBad={rangeBad}
                        onSave={save}
                        onCancel={() => setEditing(null)}
                      />
                    </td>
                  </tr>
                ) : (
                  <tr key={x.id} className={x.is_active ? undefined : 'muted'}>
                    <td>
                      <span
                        aria-hidden
                        style={{
                          display: 'inline-block',
                          width: '0.75rem',
                          height: '0.75rem',
                          borderRadius: '50%',
                          background: x.color,
                          marginRight: '0.5rem',
                        }}
                      />
                      {x.labels?.fr || x.code}
                      {!x.is_active && (
                        <span className="muted"> ({t('admin.roomTypes.retired')})</span>
                      )}
                      <div style={{ marginTop: '0.15rem' }}>
                        <button
                          type="button"
                          className="ghost small"
                          disabled={busy}
                          onClick={() => {
                            setDraft(draftFrom(x));
                            setEditing(x.id);
                            setNote(null);
                          }}
                        >
                          {t('common.edit')}
                        </button>
                      </div>
                    </td>
                    <td className="muted">{x.code}</td>
                    <td>{x.min_beds}</td>
                    <td>{x.max_beds}</td>
                    <td className={x.grade_delta < 0 ? 'warn-text' : 'muted'}>
                      {x.grade_delta > 0 ? `+${x.grade_delta}` : x.grade_delta}
                    </td>
                    <td>
                      {x.rooms_using > 0
                        ? t('admin.roomTypes.roomsUsing', { count: x.rooms_using })
                        : t('admin.roomTypes.unused')}
                    </td>
                    <td>
                      <button
                        type="button"
                        className="ghost small"
                        disabled={busy}
                        onClick={() => void remove(x)}
                        title={
                          x.deletable
                            ? t('common.delete')
                            : t('admin.roomTypes.deleteBlocked', { count: x.rooms_using })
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
            <TypeEditor
              draft={draft}
              setDraft={setDraft}
              busy={busy}
              rangeBad={rangeBad}
              onSave={save}
              onCancel={() => setEditing(null)}
            />
          </div>
        )}
      </div>
    </>
  );
}

function TypeEditor({
  draft,
  setDraft,
  busy,
  rangeBad,
  onSave,
  onCancel,
}: {
  draft: Draft;
  setDraft: (d: Draft) => void;
  busy: boolean;
  rangeBad: boolean;
  onSave: () => Promise<void>;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const creating = draft.code === '' && !draft.labels.fr;
  return (
    <div className="grid-controls">
      <div>
        <label>{t('admin.roomTypes.code')}</label>
        <input
          value={draft.code}
          disabled={!creating}
          placeholder="triple"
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
        <label>{t('admin.roomTypes.minBeds')}</label>
        <input
          type="number"
          min={1}
          value={draft.minBeds}
          onChange={(e) => setDraft({ ...draft, minBeds: e.target.value })}
        />
      </div>
      <div>
        <label>{t('admin.roomTypes.maxBeds')}</label>
        <input
          type="number"
          min={1}
          value={draft.maxBeds}
          onChange={(e) => setDraft({ ...draft, maxBeds: e.target.value })}
        />
        {rangeBad && <p className="error-text">{t('admin.roomTypes.rangeBad')}</p>}
      </div>
      <div>
        <label>{t('admin.roomTypes.gradeDelta')}</label>
        <input
          type="number"
          value={draft.gradeDelta}
          onChange={(e) => setDraft({ ...draft, gradeDelta: e.target.value })}
        />
        <p className="muted">{t('admin.roomTypes.gradeDeltaHint')}</p>
      </div>
      <div>
        <label>{t('admin.roomTypes.color')}</label>
        <input
          type="color"
          value={draft.color}
          onChange={(e) => setDraft({ ...draft, color: e.target.value })}
        />
      </div>
      <div>
        <label>{t('admin.roomTypes.sort')}</label>
        <input
          type="number"
          value={draft.sort}
          onChange={(e) => setDraft({ ...draft, sort: e.target.value })}
        />
      </div>
      <div>
        <label>{t('admin.roomTypes.active')}</label>
        <input
          type="checkbox"
          checked={draft.active}
          onChange={(e) => setDraft({ ...draft, active: e.target.checked })}
        />
      </div>
      <div className="row" style={{ gridColumn: '1 / -1', marginTop: '0.6rem' }}>
        <button className="primary" disabled={busy || rangeBad} onClick={() => void onSave()}>
          {t('common.save')}
        </button>
        <button className="ghost" disabled={busy} onClick={onCancel}>
          {t('common.cancel')}
        </button>
      </div>
    </div>
  );
}
