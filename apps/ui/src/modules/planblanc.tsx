/**
 * The Plan Blanc module's route group, mounted at `/plan-blanc/*`.
 *
 * Same contract as every other module: one component, relative nested
 * routes, `ModulePageProps` in.
 *
 * The index redirects to the trigger rather than to a dashboard because the
 * module has no neutral landing state. Somebody arriving here is either
 * deciding whether to open the surge or dealing with one that is open, and
 * both of those live on the same screen.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { PbTriggerPage } from '../pages/planblanc/Trigger';
import { PbCapacityPage } from '../pages/planblanc/Capacity';
import { PbRecallsPage } from '../pages/planblanc/Recalls';
import { PbJournalPage } from '../pages/planblanc/Journal';
import type { ModulePageProps } from './index';

export function PlanBlancModule({ boot, user, module }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="declenchement" replace />} />
      <Route path="declenchement" element={<PbTriggerPage boot={boot} user={user} module={module} />} />
      <Route path="capacite" element={<PbCapacityPage boot={boot} user={user} module={module} />} />
      <Route path="rappels" element={<PbRecallsPage boot={boot} user={user} module={module} />} />
      <Route path="journal" element={<PbJournalPage boot={boot} user={user} module={module} />} />
      <Route path="*" element={<Navigate to="declenchement" replace />} />
    </Routes>
  );
}
