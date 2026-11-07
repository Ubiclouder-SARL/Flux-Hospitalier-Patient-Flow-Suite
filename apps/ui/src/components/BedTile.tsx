/**
 * A single bed on the cockpit board.
 *
 * Two independent colour channels carry the two things a coordinator reads at
 * once: the tile background is the bed *state* (green free / red occupied),
 * while a thin bar on the right edge is the patient's *specialty*. Keeping them
 * separate is what makes "occupied by cardiology" legible without reading text.
 *
 * On top of that, the patient row is built for fast reading: a sex glyph beside
 * the name, the age as a band-coloured numeral with its band icon, profile tags
 * as icons, and any safety/privacy *situation* flags in a loud, bordered badge.
 */
import type { BedTile as BedTileModel } from '../types';
import type { IconIndex } from '../iconIndex';
import { useTranslation } from 'react-i18next';
import { Icon } from './Icon';
import { SITUATION } from '../situations';

interface Props {
  bed: BedTileModel;
  index: IconIndex;
  lang: string;
  onSelect?: (bed: BedTileModel) => void;
}

export function BedTile({ bed, index, lang, onSelect }: Props) {
  const { t } = useTranslation();
  const p = bed.patient;

  const situationTags = p ? p.profile_tags.filter((tag) => tag in SITUATION) : [];
  const normalTags = p ? p.profile_tags.filter((tag) => !(tag in SITUATION)) : [];

  return (
    <button
      type="button"
      className={`bed ${bed.state}`}
      onClick={() => onSelect?.(bed)}
      title={`${bed.label} — ${t(`bed.${bed.state}`)}`}
    >
      {p?.specialty_color && (
        <span
          className="specialty-bar"
          style={{ background: p.specialty_color }}
          aria-hidden="true"
        />
      )}

      <span className="bed-top">
        <span className="bed-label">{bed.label}</span>
        <span className="chip grade" title={t('common.grade')}>
          {bed.grade}
        </span>
        <span className="bed-state">{t(`bed.${bed.state}`)}</span>
      </span>

      {p ? (
        <>
          <span className="patient-name">
            <Icon
              name={p.sex}
              size={13}
              className="sex"
              title={t(`sex.${p.sex}`, { defaultValue: p.sex })}
            />
            {p.display}
          </span>

          <span className="patient-meta">
            {p.band_code && (
              <span
                className="age-pill"
                style={{ borderColor: p.band_color ?? '#94a3b8', color: p.band_color ?? '#94a3b8' }}
                title={`${index.bandLabel(p.band_code, lang) ?? p.band_code}`}
              >
                <Icon name={index.bandIcon(p.band_code) ?? 'dot'} size={13} />
                <b className="age-num">{p.age}</b>
              </span>
            )}
            {normalTags.map((tag) => (
              <Icon
                key={tag}
                name={index.tagIcon(tag) ?? 'dot'}
                size={13}
                className="tag-ico"
                title={index.tagLabel(tag, lang) ?? tag}
              />
            ))}
            {p.is_overflow && <span className="chip overflow">{t('bed.overflow')}</span>}
            {p.move_count > 0 && (
              <span className="chip">{t('bed.moves', { count: p.move_count })}</span>
            )}
            {p.companion_relation && (
              <span className="chip companion" title={t('bed.companionTitle')}>
                <Icon name="users" size={13} />
                {t(`companion.${p.companion_relation}`, {
                  defaultValue: p.companion_relation,
                })}
                {p.companion_sex && (
                  <Icon
                    name={p.companion_sex}
                    size={11}
                    className="companion-sex"
                    title={t(`sex.${p.companion_sex}`, { defaultValue: p.companion_sex })}
                  />
                )}
              </span>
            )}
            {p.companion_overnight && (
              <span className="chip companion-overnight" title={t('bed.companionOvernight')}>
                +1 {t('bed.night')}
              </span>
            )}
          </span>

          {situationTags.length > 0 && (
            <span className="situation-row">
              {situationTags.map((tag) => (
                <span
                  key={tag}
                  className={`sit-badge ${SITUATION[tag]}`}
                  title={index.tagLabel(tag, lang) ?? tag}
                >
                  <Icon name={index.tagIcon(tag) ?? 'dot'} size={13} />
                </span>
              ))}
            </span>
          )}
        </>
      ) : (
        <span className="patient-name muted">—</span>
      )}

      {bed.movements.length > 0 && (
        <span className="tag-list">
          {bed.movements.map((m, i) => (
            <span className={`chip move-${m.direction}`} key={`${m.kind}-${i}`}>
              {m.direction === 'in' ? '↓' : '↑'}{' '}
              {new Date(m.scheduled_at).toLocaleString(lang, {
                hour: '2-digit',
                minute: '2-digit',
                day: '2-digit',
                month: '2-digit',
              })}
            </span>
          ))}
        </span>
      )}

      {bed.flags.length > 0 && (
        <span className="tag-list">
          {bed.flags.map((f) => {
            const advisory = f.startsWith('companion_');
            return (
              <span
                className={`chip ${advisory ? 'companion-warn' : ''}`.trim()}
                key={f}
                title={t(`tileFlag.${f}`, { defaultValue: f })}
              >
                {advisory && <Icon name="warn" size={12} />}
                {t(`tileFlag.${f}`, { defaultValue: f })}
              </span>
            );
          })}
        </span>
      )}
    </button>
  );
}
