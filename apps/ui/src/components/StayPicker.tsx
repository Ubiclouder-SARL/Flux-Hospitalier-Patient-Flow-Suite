/**
 * Search-based picker for an in-hospital stay.
 *
 * Replaces `<select>` of every active patient. A dropdown of three hundred
 * names is not a picker, it is a scroll, and at a reception desk it fails in
 * the specific way that matters: two patients called Marie Dupont are
 * indistinguishable until you can see the bed and the unit, and by then
 * someone may have been visited by the wrong family.
 *
 * So this filters as you type across name, bed and unit, and every result
 * shows all three.
 *
 * Matching is accent-insensitive on purpose. French names carry diacritics
 * that the person typing does not have on their keyboard and will not stop to
 * produce: "eugene" has to find "Eugène", and "anaise" has to find "Anaïs".
 * A picker that requires the accent to be typed correctly is a picker that
 * says the patient is not here when he is.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { StayView } from '../types';

interface Props {
  stays: StayView[];
  /** Human label for a bed id. */
  bedLabel: (bedId: string) => string;
  /** Unit name for a bed id. */
  unitName: (bedId: string) => string;
  value: string;
  onChange: (stayId: string) => void;
  id?: string;
  placeholder?: string;
}

/**
 * Accent- and case-insensitive folding.
 *
 * Exported because list-filtering screens (Exits) need the same behaviour as
 * the picker. Two spellings of the same rule drift apart, and the drift shows
 * up as "I searched for Eugène and it found nothing" in one screen but not
 * the other.
 */
export const foldQuery = (s: string) =>
  s
    .toLowerCase()
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '');

/** How many results to show before telling the user to narrow down. */
const MAX_SHOWN = 12;

export function StayPicker({
  stays,
  bedLabel,
  unitName,
  value,
  onChange,
  id,
  placeholder,
}: Props) {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const selected = useMemo(() => stays.find((s) => s.id === value) ?? null, [stays, value]);

  const results = useMemo(() => {
    const q = foldQuery(query.trim());
    if (!q) return stays.slice(0, MAX_SHOWN);
    const words = q.split(/\s+/);
    return stays
      .filter((s) => {
        const hay = foldQuery(
          `${s.patient_name} ${bedLabel(s.bed_id)} ${unitName(s.bed_id)}`,
        );
        // Every word has to appear somewhere, in any field, in any order.
        return words.every((w) => hay.includes(w));
      })
      .slice(0, MAX_SHOWN);
  }, [stays, query, bedLabel, unitName]);

  const totalMatching = useMemo(() => {
    const q = foldQuery(query.trim());
    if (!q) return stays.length;
    const words = q.split(/\s+/);
    return stays.filter((s) => {
      const hay = foldQuery(`${s.patient_name} ${bedLabel(s.bed_id)} ${unitName(s.bed_id)}`);
      return words.every((w) => hay.includes(w));
    }).length;
  }, [stays, query, bedLabel, unitName]);

  // Close on a click outside. Without this the list stays open over whatever
  // the operator clicked next, which on a shared touchscreen means a
  // selection nobody made.
  useEffect(() => {
    if (!open) return;
    const onDoc = (e: MouseEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onDoc);
    return () => document.removeEventListener('mousedown', onDoc);
  }, [open]);

  useEffect(() => {
    setActive(0);
  }, [query]);

  const pick = useCallback(
    (s: StayView) => {
      onChange(s.id);
      setOpen(false);
      setQuery('');
    },
    [onChange],
  );

  const onKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setOpen(true);
      setActive((a) => Math.min(a + 1, results.length - 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((a) => Math.max(a - 1, 0));
    } else if (e.key === 'Enter') {
      if (open && results[active]) {
        e.preventDefault();
        pick(results[active]);
      }
    } else if (e.key === 'Escape') {
      setOpen(false);
    }
  };

  if (selected) {
    return (
      <div className="stay-picker selected" ref={rootRef}>
        <div className="stay-picker-chosen">
          <span className="stay-picker-name">{selected.patient_name}</span>
          <span className="stay-picker-where">
            {bedLabel(selected.bed_id)} · {unitName(selected.bed_id)}
          </span>
          {selected.companion_relation && (
            <span className="stay-picker-companion">
              {t('stayPicker.companion')}: {selected.companion_relation}
            </span>
          )}
        </div>
        <button
          type="button"
          className="ghost stay-picker-clear"
          aria-label={t('stayPicker.change')}
          onClick={() => {
            onChange('');
            setOpen(true);
            inputRef.current?.focus();
          }}
        >
          {t('stayPicker.change')}
        </button>
        {/* Kept mounted so focus has somewhere to return to; hidden behind the
            chosen card until the operator asks to change. It carries the id so
            the surrounding <label for> keeps resolving in this state too —
            an id on the wrapper div leaves the label pointing at a non-control,
            which reads as an unnamed combobox to a screen reader. */}
        <input
          ref={inputRef}
          id={id}
          className="stay-picker-hidden-input"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onFocus={() => setOpen(true)}
          onKeyDown={onKeyDown}
          aria-label={t('stayPicker.searchAria')}
        />
      </div>
    );
  }

  return (
    <div className="stay-picker" ref={rootRef}>
      <input
        ref={inputRef}
        id={id}
        type="text"
        className="stay-picker-input"
        value={query}
        placeholder={placeholder ?? t('stayPicker.placeholder')}
        aria-label={t('stayPicker.searchAria')}
        onChange={(e) => {
          setQuery(e.target.value);
          setOpen(true);
        }}
        onFocus={() => setOpen(true)}
        onKeyDown={onKeyDown}
        role="combobox"
        aria-expanded={open}
        aria-controls={`${id ?? 'stay-picker'}-list`}
        aria-autocomplete="list"
      />
      {open && (
        <ul className="stay-picker-list" id={`${id ?? 'stay-picker'}-list`} role="listbox">
          {results.length === 0 ? (
            <li className="stay-picker-none">{t('stayPicker.noResult')}</li>
          ) : (
            results.map((s, i) => (
              <li key={s.id}>
                <button
                  type="button"
                  role="option"
                  aria-selected={i === active}
                  className={`stay-picker-option${i === active ? ' active' : ''}`}
                  onMouseEnter={() => setActive(i)}
                  onClick={() => pick(s)}
                >
                  <span className="stay-picker-name">{s.patient_name}</span>
                  <span className="stay-picker-where">
                    {bedLabel(s.bed_id)} · {unitName(s.bed_id)}
                  </span>
                  {s.companion_relation && (
                    <span className="stay-picker-companion">{s.companion_relation}</span>
                  )}
                </button>
              </li>
            ))
          )}
          {totalMatching > results.length && (
            <li className="stay-picker-more">
              {t('stayPicker.moreHidden', {
                shown: results.length,
                total: totalMatching,
              })}
            </li>
          )}
        </ul>
      )}
    </div>
  );
}
