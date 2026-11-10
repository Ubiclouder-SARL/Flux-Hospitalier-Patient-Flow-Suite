/**
 * The acknowledgment gate.
 *
 * This dialog is where the whole safety model becomes visible to the user.
 * The backend never says "no" in prose — it returns check codes with a
 * severity and an override role, and this component turns that into a
 * decision the user has to consciously make.
 *
 * Three outcomes:
 *   - a check nobody can override  -> proceed is disabled, full stop
 *   - warnings / approvals         -> proceed unlocks only once every one is
 *                                   individually acknowledged
 *   - nothing                      -> proceed immediately
 *
 * Acknowledging per check rather than with one blanket checkbox is deliberate:
 * ticking a single box next to three unrelated problems is how someone
 * approves something they did not read.
 */
import { useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CheckView, Evaluation } from '../types';

interface Props {
  evaluation: Evaluation;
  title: string;
  confirmLabel: string;
  onConfirm: (acknowledged: string[]) => void;
  onCancel: () => void;
  busy?: boolean;
}

/** The backend sends params as an array of pairs; i18next wants an object. */
function paramObject(params: CheckView['params']): Record<string, string> {
  const obj: Record<string, string> = {};
  for (const [k, v] of params) {
    // Timestamps arrive as RFC3339; show them the way the user's locale reads.
    obj[k] = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}/.test(v) ? new Date(v).toLocaleString() : v;
  }
  return obj;
}

const GROUPS = [
  { key: 'block', label: 'check.blockers', tone: 'block' },
  { key: 'approval', label: 'check.approvals', tone: 'approval' },
  { key: 'warn', label: 'check.warnings', tone: 'warn' },
  { key: 'info', label: 'check.informational', tone: 'info' },
] as const;

export function CheckDialog({
  evaluation,
  title,
  confirmLabel,
  onConfirm,
  onCancel,
  busy,
}: Props) {
  const { t, i18n } = useTranslation();
  const [acked, setAcked] = useState<Set<string>>(new Set());

  // Some checks carry optional params (a blocking stay's end time, a block's
  // reason). Rather than fake conditional text inside one string, the richer
  // wording lives in its own `<key>_until` / `<key>_reason` entry and we use
  // it only when the param is actually there.
  function messageFor(c: CheckView): string {
    const p = paramObject(c.params);
    // A required room attribute arrives as its machine name. Translate it here
    // rather than shipping nine pre-formatted strings from the server: the
    // check carries the fact, the locale decides how to say it.
    if (p.attribute) p.attribute = t(`roomAttr.${p.attribute}`);
    if (p.reason && i18n.exists(`${c.i18n_key}_reason`)) return t(`${c.i18n_key}_reason`, p);
    if (p.until && i18n.exists(`${c.i18n_key}_until`)) return t(`${c.i18n_key}_until`, p);
    return t(c.i18n_key, p);
  }

  const bySeverity = useMemo(() => {
    const map: Record<string, CheckView[]> = {};
    for (const c of evaluation.checks) {
      (map[c.severity] ??= []).push(c);
    }
    return map;
  }, [evaluation]);

  // Anything the current role cannot override is a hard stop regardless of
  // what the user is willing to sign off on.
  const hardBlocked = evaluation.forbidden.length > 0;

  // Only checks that are not purely informational need a tick.
  const needs = useMemo(
    () => evaluation.checks.filter((c) => c.severity !== 'info'),
    [evaluation],
  );
  const allAcked = needs.every((c) => acked.has(c.code));
  const canProceed = !hardBlocked && allAcked && !busy;

  const toggle = (code: string) =>
    setAcked((prev) => {
      const next = new Set(prev);
      if (next.has(code)) next.delete(code);
      else next.add(code);
      return next;
    });

  return (
    <div className="modal-backdrop" role="dialog" aria-modal="true" aria-label={title}>
      <div className="modal">
        <div className="modal-head">
          <h2>{title}</h2>
          {hardBlocked ? (
            <span className="badge block">{t('check.blockedTitle')}</span>
          ) : needs.length > 0 ? (
            <span className="badge warn">{t('check.needAckTitle')}</span>
          ) : (
            <span className="badge info">{t('check.looksGood')}</span>
          )}
        </div>

        <div className="modal-body">
          {hardBlocked && (
            <p className="error-text">{t('check.cannotProceed')}</p>
          )}

          {needs.length === 0 && !hardBlocked && (
            <p className="ok-text">{t('check.looksGood')}</p>
          )}

          {GROUPS.map((g) => {
            const items = bySeverity[g.key];
            if (!items?.length) return null;
            return (
              <div key={g.key}>
                <h3 className="muted" style={{ textTransform: 'uppercase', fontSize: '0.7rem' }}>
                  {t(g.label)}
                </h3>
                {items.map((c) => {
                  const required = c.severity !== 'info';
                  return (
                    <div className={`check ${g.tone}`} key={c.code}>
                      <div style={{ flex: 1 }}>
                        <div>{messageFor(c)}</div>
                        <div className="code">
                          {c.code}
                          {c.override_role && ` · ${t(`role.${c.override_role}`)}`}
                        </div>
                      </div>

                      {required && !hardBlocked && (
                        <label
                          style={{
                            display: 'flex',
                            alignItems: 'flex-start',
                            gap: '0.4rem',
                            marginBottom: 0,
                            maxWidth: '180px',
                            cursor: 'pointer',
                          }}
                        >
                          <input
                            type="checkbox"
                            style={{ width: 'auto', marginTop: '0.15rem' }}
                            checked={acked.has(c.code)}
                            onChange={() => toggle(c.code)}
                          />
                          <span style={{ fontSize: '0.75rem' }}>{t('check.acknowledge')}</span>
                        </label>
                      )}
                    </div>
                  );
                })}
              </div>
            );
          })}
        </div>

        <div className="modal-foot">
          <button onClick={onCancel} disabled={busy}>
            {t('common.cancel')}
          </button>
          <button
            className={hardBlocked ? 'danger' : 'primary'}
            disabled={!canProceed}
            onClick={() => onConfirm([...acked])}
          >
            {busy ? t('common.loading') : confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
