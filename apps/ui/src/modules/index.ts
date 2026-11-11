/**
 * The frontend half of the module registry.
 *
 * The backend (`crates/pm-server/src/modules.rs`) owns the truth: which
 * modules exist, who may open them, what they are called, which events they
 * own. It ships all of that in `bootstrap.modules`, so nothing here repeats a
 * label, a permission or a topic.
 *
 * What lives here is the one thing the server cannot know — which React
 * component renders each module. That is the whole contract:
 *
 *   backend declares the module  →  this maps it to a component
 *
 * A module declared but not mapped renders the "not installed" notice rather
 * than a blank screen, so a typo surfaces as a sentence instead of a mystery.
 */
import type { ComponentType } from 'react';
import type { Bootstrap, CurrentUser, ModuleNavItem, ModuleView } from '../types';
import { atLeast } from '../roles';
import { LitsModule } from './lits';
import { HygieneModule } from './hygiene';
import { MaterielModule } from './materiel';
import { RepasModule } from './repas';
import { TransportsModule } from './transports';
import { ServicesModule } from './services';
import { VisitesModule } from './visites';
import { PlanBlancModule } from './planblanc';
import { WallPage } from '../pages/Wall';
import { HkBoardPage } from '../pages/hk/Board';
import { AssetBoardPage } from '../pages/asset/Board';
import { MealBoardPage } from '../pages/meal/Board';
import { TransportBoardPage } from '../pages/transport/Board';
import { ServiceBoardPage } from '../pages/service/Board';
import { VisitBoardPage } from '../pages/visit/Board';
import { PbWallPage } from '../pages/planblanc/Wall';

/** What every module page receives. */
export interface ModulePageProps {
  boot: Bootstrap;
  user: CurrentUser;
  module: ModuleView;
}

/** Which component renders each module's routes. */
export const MODULE_PAGES: Record<string, ComponentType<ModulePageProps>> = {
  lits: LitsModule,
  hygiene: HygieneModule,
  materiel: MaterielModule,
  repas: RepasModule,
  transports: TransportsModule,
  services: ServicesModule,
  visites: VisitesModule,
  'plan-blanc': PlanBlancModule,
};

/** Which component renders each module's wall / TV board. */
export const MODULE_WALLS: Record<string, ComponentType<ModulePageProps>> = {
  lits: WallPage,
  hygiene: HkBoardPage,
  materiel: AssetBoardPage,
  repas: MealBoardPage,
  transports: TransportBoardPage,
  services: ServiceBoardPage,
  visites: VisitBoardPage,
  'plan-blanc': PbWallPage,
};

/** Every module the backend declared, in presentation order. */
export function moduleViews(boot: Bootstrap): ModuleView[] {
  return boot.modules ?? [];
}

export function findModule(boot: Bootstrap, id: string | undefined): ModuleView | undefined {
  if (!id) return undefined;
  return moduleViews(boot).find((m) => m.id === id);
}

/**
 * Where `/` should land: the first module this user can actually open.
 *
 * Falls back to the Lits cockpit. Lits is open to every authenticated role,
 * so in practice the fallback never fires; if it ever does, the `/lits/*`
 * route renders the access notice rather than redirecting again, which is what
 * keeps this from becoming a loop.
 */
export function homePath(boot: Bootstrap): string {
  const home = moduleViews(boot).find((m) => m.openable);
  return home?.default_path ?? '/lits/cockpit';
}

/** The module a pathname belongs to, by its leading segment. */
export function moduleForPath(boot: Bootstrap, pathname: string): ModuleView | undefined {
  return findModule(boot, pathname.split('/')[1]);
}

/** Nav entries this user may see inside a module. */
export function visibleNav(view: ModuleView, role: string): ModuleNavItem[] {
  return view.nav.filter((item) => atLeast(role, item.min_role));
}

/**
 * Does this live event belong to `moduleId`?
 *
 * Topics are declared as *prefixes*, so a module can start publishing
 * `bed.block.changed` next month and every consumer picks it up without being
 * edited. That is what stops one module's churn from redrawing another's
 * screen — and, in the other direction, stops a wall board going quiet because
 * someone renamed a topic in a module nobody thought to check.
 */
export function topicBelongsTo(boot: Bootstrap, moduleId: string, kind: string): boolean {
  const mod = findModule(boot, moduleId);
  return !!mod && mod.event_topics.some((prefix) => kind.startsWith(prefix));
}

/**
 * A matcher for `useLive`: fires the callback only for this module's events.
 *
 * `extra` covers the cross-cutting families a page also cares about — the bed
 * board redraws on `config.` too, because a grade change is a board change.
 */
export function liveMatcher(
  boot: Bootstrap,
  moduleId: string,
  onEvent: () => void,
  extra: string[] = [],
): (ev: { kind: string }) => void {
  return (ev) => {
    if (topicBelongsTo(boot, moduleId, ev.kind) || extra.some((p) => ev.kind.startsWith(p))) {
      onEvent();
    }
  };
}
