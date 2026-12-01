/**
 * The generic fiche renderer.
 *
 * This is the piece that makes the form engine real: it draws whatever form a
 * `FormSchema` describes — sections of typed fields — and collects the answers.
 * Nothing here knows about Braden, or admission, or any particular fiche. A
 * hospital invents a new form by writing a template; this component renders it
 * without a code change. That is the entire point of a data-driven form engine.
 *
 * The field types are deliberately few and cover what a paper fiche actually
 * uses: text, a number, a choice from a list, a yes/no, a date. A `choice`
 * option carries the value that gets summed when the template scores the form,
 * so a Braden subscale of "Sérieusement limité" contributes 2 without the
 * renderer knowing it is scoring anything — it just hands back the values.
 *
 * The renderer is presentational plus a little state: it owns the answer map
 * and hands it to `onSubmit`. The score is computed server-side on submit, so
 * the renderer never pretends to know the scoring rules; it shows whatever the
 * submit result carries.
 */
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { FormField, FormSchema } from '../types';

interface Props {
  schema: FormSchema;
  /** Called with the collected answers. Return a promise so the button can show busy. */
  onSubmit: (answers: Record<string, unknown>) => void | Promise<void>;
  /** Disables every control (no permission, or a submit is in flight). */
  disabled?: boolean;
  /** Optional prefill, e.g. redrafting a saved response. */
  initial?: Record<string, unknown>;
  submitLabel?: string;
}

export function FormRenderer({ schema, onSubmit, disabled, initial, submitLabel }: Props) {
  const { t } = useTranslation();
  const [answers, setAnswers] = useState<Record<string, unknown>>(initial ?? {});
  const [busy, setBusy] = useState(false);

  const set = (key: string, value: unknown) =>
    setAnswers((a) => ({ ...a, [key]: value }));

  const sections = schema.sections ?? [];

  async function submit() {
    setBusy(true);
    try {
      await onSubmit(answers);
    } finally {
      setBusy(false);
    }
  }

  if (sections.length === 0) {
    return <p className="pb-hint">{t('forms.empty', 'Cette fiche ne contient aucun champ.')}</p>;
  }

  return (
    <div className="form-renderer">
      {sections.map((section) => (
        <fieldset key={section.key} className="form-section" disabled={disabled || busy}>
          <legend>{section.label}</legend>
          {section.fields.map((field) => (
            <FieldControl
              key={field.key}
              field={field}
              value={answers[field.key]}
              onChange={(v) => set(field.key, v)}
            />
          ))}
        </fieldset>
      ))}
      <button
        type="button"
        className="primary"
        disabled={disabled || busy}
        onClick={() => void submit()}
      >
        {busy ? t('common.saving', '…') : submitLabel ?? t('forms.submit', 'Valider la fiche')}
      </button>
    </div>
  );
}

function FieldControl({
  field,
  value,
  onChange,
}: {
  field: FormField;
  value: unknown;
  onChange: (v: unknown) => void;
}) {
  const id = `f-${field.key}`;
  const req = field.required ? { required: true } : {};

  switch (field.type) {
    case 'number':
      return (
        <div className="form-field">
          <label htmlFor={id}>{field.label}</label>
          <input
            id={id}
            type="number"
            value={(value as string | number | undefined) ?? ''}
            onChange={(e) =>
              onChange(e.target.value === '' ? undefined : Number(e.target.value))
            }
            {...req}
          />
        </div>
      );
    case 'choice':
      return (
        <div className="form-field">
          <label htmlFor={id}>{field.label}</label>
          <select
            id={id}
            value={(value as string | number | undefined) ?? ''}
            onChange={(e) => {
              const raw = e.target.value;
              if (raw === '') {
                onChange(undefined);
                return;
              }
              // Preserve numeric option values as numbers so scoring sums them.
              const opt = field.options?.find((o) => String(o.value) === raw);
              onChange(opt ? opt.value : raw);
            }}
            {...req}
          >
            <option value="">—</option>
            {(field.options ?? []).map((o) => (
              <option key={String(o.value)} value={String(o.value)}>
                {o.label}
              </option>
            ))}
          </select>
        </div>
      );
    case 'boolean':
      return (
        <div className="form-field form-field-inline">
          <input
            id={id}
            type="checkbox"
            checked={value === true}
            onChange={(e) => onChange(e.target.checked)}
          />
          <label htmlFor={id}>{field.label}</label>
        </div>
      );
    case 'date':
      return (
        <div className="form-field">
          <label htmlFor={id}>{field.label}</label>
          <input
            id={id}
            type="date"
            value={(value as string | undefined) ?? ''}
            onChange={(e) => onChange(e.target.value || undefined)}
            {...req}
          />
        </div>
      );
    case 'text':
    default:
      return (
        <div className="form-field">
          <label htmlFor={id}>{field.label}</label>
          <input
            id={id}
            type="text"
            value={(value as string | undefined) ?? ''}
            onChange={(e) => onChange(e.target.value)}
            {...req}
          />
        </div>
      );
  }
}