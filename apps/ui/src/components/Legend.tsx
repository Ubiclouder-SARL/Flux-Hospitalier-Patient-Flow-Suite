import { useTranslation } from 'react-i18next';

const STATES = [
  'free',
  'occupied',
  'reserved',
  'cleaning',
  'blocked',
  'buffered',
  'out_of_service',
] as const;

/**
 * The colour key. Always visible on the cockpit: if a coordinator has to ask
 * what grey means, the board has failed.
 */
export function Legend() {
  const { t } = useTranslation();
  return (
    <div className="legend">
      {STATES.map((s) => {
        const token = `--bed-${s.replaceAll('_', '-')}`;
        return (
          <span className="key" key={s}>
            <span
              className="swatch"
              style={{
                background: `var(${token}-bg)`,
                borderLeftColor: `var(${token})`,
              }}
            />
            {t(`bed.${s}`)}
          </span>
        );
      })}
    </div>
  );
}
