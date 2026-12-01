/**
 * Fiches — the form engine's face.
 *
 * This screen is deliberately generic. It lists the active templates and, for
 * whichever one you pick, renders the form from the template's own schema via
 * the shared `FormRenderer`. There is no Braden form here, no admission form
 * here — there is one renderer and a pile of templates, and the combination is
 * whatever the hospital has authored. That is the whole promise of a data-driven
 * form engine, and this page is where you can see it: pick a different template,
 * get a different form, no code changed.
 *
 * A fiche can be bound to a patient and, during a crisis, to the running
 * activation, so the answer can be found again from either end. The score is
 * computed by the server from the schema snapshot the response carries, so a
 * scale like Braden comes back with a total and a band, and a plain intake form
 * comes back with neither — both correct, neither special-cased here.
 */
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { api } from '../../api';
import { PrintButton, printStamp } from '../../print';
import { FilterBar } from '../../components/FilterBar';
import { FormRenderer } from '../../components/FormRenderer';
import { ActivationPicker, usePbActivations } from './shared';
import type {
  Bootstrap,
  CurrentUser,
  FormResponse,
  FormTemplate,
  ModuleView,
  PatientView,
} from '../../types';

interface Props {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

export function FichesPage(_props: Props) {
  const { t } = useTranslation();
  const picker = usePbActivations();
  const [templates, setTemplates] = useState<FormTemplate[]>([]);
  const [templateId, setTemplateId] = useState('');
  const [responses, setResponses] = useState<FormResponse[]>([]);
  const [patients, setPatients] = useState<PatientView[]>([]);
  const [patientId, setPatientId] = useState('');
  const [bindActivation, setBindActivation] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lastResult, setLastResult] = useState<FormResponse | null>(null);

  const template = useMemo(
    () => templates.find((x) => x.id === templateId) ?? null,
    [templates, templateId],
  );

  const load = useCallback(async () => {
    try {
      const [tpls, resp] = await Promise.all([
        api.forms.templates({ status: 'active' }),
        picker.activeId
          ? api.forms.responses({ activation_id: picker.activeId })
          : api.forms.responses(),
      ]);
      setTemplates(tpls);
      setTemplateId((cur) => (cur && tpls.some((x) => x.id === cur) ? cur : tpls[0]?.id ?? ''));
      setResponses(resp);
      setError(null);
    } catch (e) {
      setError(String(e));
    }
  }, [picker.activeId]);

  useEffect(() => {
    void load();
  }, [load]);

  // The patient picker is only needed to bind a fiche; load it lazily so the
  // screen opens fast and a big patient list is not fetched on every refresh.
  useEffect(() => {
    if (patients.length) return;
    (async () => {
      try {
        setPatients(await api.patients());
      } catch {
        // Non-fatal: the fiche can still be filled unbound.
      }
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  async function submit(answers: Record<string, unknown>) {
    if (!template) return;
    setBusy(true);
    try {
      const res = await api.forms.submitResponse({
        template_id: template.id,
        patient_id: patientId || null,
        activation_id: bindActivation ? picker.activeId || null : null,
        answers,
      });
      // Refetch the response so the snapshot + score come back as stored.
      const all = await api.forms.responses();
      const mine = all.find((r) => r.id === res.response_id) ?? null;
      setLastResult(mine);
      setResponses(all.filter((r) => (picker.activeId ? r.activation_id === picker.activeId : true)));
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="page-head">
        <h1>{t('forms.title')}</h1>
        <div className="controls">
          {lastResult && (
            <PrintButton
              doc={() => ({
                title: lastResult.template_code,
                subtitle: `${t('forms.score')}: ${lastResult.score ?? '—'}${
                  lastResult.score_band ? ` (${lastResult.score_band})` : ''
                }`,
                fields: Object.entries(lastResult.answers).map(([k, v]) => ({
                  label: k,
                  value: String(v ?? '—'),
                })),
                notes: `${lastResult.patient_name ?? ''} · ${printStamp(lastResult.filled_at)}`,
                signature: t('pb.trigger.signature'),
              })}
            />
          )}
        </div>
      </div>

      <FilterBar onRefresh={() => void load()} busy={busy}>
        <ActivationPicker state={picker} />
        <div className="filter-group">
          <label htmlFor="fiche-template">{t('forms.template')}</label>
          <select
            id="fiche-template"
            value={templateId}
            disabled={busy}
            onChange={(e) => setTemplateId(e.target.value)}
          >
            <option value="">—</option>
            {templates.map((tp) => (
              <option key={tp.id} value={tp.id}>
                {tp.title}
                {tp.industry ? ` · ${tp.industry}` : ''} (v{tp.version})
              </option>
            ))}
          </select>
        </div>
        <div className="filter-group">
          <label htmlFor="fiche-patient">{t('common.patient')}</label>
          <select
            id="fiche-patient"
            value={patientId}
            disabled={busy}
            onChange={(e) => setPatientId(e.target.value)}
          >
            <option value="">—</option>
            {patients.map((p) => (
              <option key={p.id} value={p.id}>
                {p.first_name} {p.last_name}
              </option>
            ))}
          </select>
        </div>
        {picker.activation && (
          <div className="filter-group filter-group-inline">
            <input
              id="fiche-bind"
              type="checkbox"
              checked={bindActivation}
              disabled={busy}
              onChange={(e) => setBindActivation(e.target.checked)}
            />
            <label htmlFor="fiche-bind">{t('forms.bindCrisis')}</label>
          </div>
        )}
      </FilterBar>

      {error && <p className="error-text">{error}</p>}

      {lastResult && (
        <div className="card pb-fiche-result">
          <h2>{t('forms.lastSaved')}</h2>
          <p>
            {t('forms.score')}:{' '}
            <strong>{lastResult.score ?? '—'}</strong>
            {lastResult.score_band ? (
              <>
                {' '}
                <span className="pb-badge">{lastResult.score_band}</span>
              </>
            ) : null}
          </p>
        </div>
      )}

      <div className="card">
        <h2>{template ? template.title : t('forms.pickTemplate')}</h2>
        {template ? (
          <FormRenderer
            key={template.id}
            schema={template.schema}
            disabled={busy}
            onSubmit={(answers) => void submit(answers)}
          />
        ) : (
          <div className="empty">{t('forms.noTemplates')}</div>
        )}
      </div>

      <div className="card">
        <h2>{t('forms.recentResponses')}</h2>
        {responses.length === 0 ? (
          <div className="empty">{t('common.noResults')}</div>
        ) : (
          <table>
            <thead>
              <tr>
                <th>{t('forms.template')}</th>
                <th>{t('common.patient')}</th>
                <th>{t('forms.score')}</th>
                <th>{t('forms.filledBy')}</th>
                <th>{t('forms.filledAt')}</th>
              </tr>
            </thead>
            <tbody>
              {responses.map((r) => (
                <tr key={r.id}>
                  <td>
                    {r.template_code} <span className="muted">v{r.template_version}</span>
                  </td>
                  <td>{r.patient_name ?? '—'}</td>
                  <td>
                    {r.score ?? '—'}
                    {r.score_band ? ` · ${r.score_band}` : ''}
                  </td>
                  <td>{r.filled_by_name ?? '—'}</td>
                  <td>{printStamp(r.filled_at)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </div>
    </>
  );
}