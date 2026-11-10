/**
 * The Lits module's route group.
 *
 * Mounted at `/lits/*` by the shell. Every path here is relative, which is
 * what lets the same component sit under any prefix and keeps the module from
 * assuming it owns the root of the app.
 *
 * This is the shape every later module follows: one component, one set of
 * nested routes, the shared `ModulePageProps` in, nothing else coupling it
 * to the platform.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { CockpitPage } from '../pages/Cockpit';
import { EntriesPage } from '../pages/Entries';
import { ExitsPage } from '../pages/Exits';
import { BlocksPage } from '../pages/Blocks';
import { PlanningPage } from '../pages/Planning';
import { AvailabilityPage } from '../pages/Availability';
import { ForecastPage } from '../pages/Forecast';
import { SupplyPage } from '../pages/Supply';
import { NegotiationPage } from '../pages/Negotiation';
import { AdminPage } from '../pages/Admin';
import type { ModulePageProps } from './index';

export function LitsModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="cockpit" replace />} />
      <Route path="cockpit" element={<CockpitPage boot={boot} user={user} />} />
      <Route path="entries" element={<EntriesPage boot={boot} user={user} />} />
      <Route path="exits" element={<ExitsPage boot={boot} user={user} />} />
      <Route path="blocks" element={<BlocksPage boot={boot} user={user} />} />
      <Route path="planning" element={<PlanningPage boot={boot} user={user} />} />
      <Route path="availability" element={<AvailabilityPage boot={boot} user={user} />} />
      <Route path="forecast" element={<ForecastPage boot={boot} user={user} />} />
      <Route path="supply" element={<SupplyPage boot={boot} user={user} />} />
      <Route path="negotiation" element={<NegotiationPage boot={boot} user={user} />} />
      <Route path="admin" element={<AdminPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="cockpit" replace />} />
    </Routes>
  );
}
