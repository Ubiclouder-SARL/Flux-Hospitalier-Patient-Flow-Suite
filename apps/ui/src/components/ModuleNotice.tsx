import { useTranslation } from 'react-i18next';
import { Icon } from './Icon';
import type { ModuleView } from '../types';

type Reason = 'unknown' | 'unbuilt' | 'denied' | 'noView';

function reasonFor(mod: ModuleView | undefined): Reason {
  if (!mod) return 'unknown';
  if (!mod.available) return 'unbuilt';
  if (!mod.accessible) return 'denied';
  return 'noView';
}

/**
 * What a module renders when it cannot render itself.
 *
 * Four distinct reasons share one component because the useful thing is to say
 * *which* one: "you lack access" and "this is not installed" send a person to
 * completely different people, and a bare 404 tells nobody anything.
 */
export function ModuleNotice({ module: mod }: { module: ModuleView | undefined }) {
  const { t } = useTranslation();
  const reason = reasonFor(mod);

  return (
    <div className="module-notice">
      <div className="module-notice-icon">
        <Icon name={mod?.icon ?? 'dot'} size={40} />
      </div>
      <h2>{mod ? t(mod.label_key) : t('moduleNotice.unknownTitle')}</h2>
      <p className="muted">{t(`moduleNotice.${reason}.body`)}</p>
      {mod?.granted_role && (
        <p className="module-notice-role">
          {t('moduleNotice.grantedAs')}: <code>{mod.granted_role}</code>
        </p>
      )}
    </div>
  );
}
