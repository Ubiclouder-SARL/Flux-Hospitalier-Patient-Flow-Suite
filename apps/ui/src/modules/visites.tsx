/**
 * The Visites module's route group, mounted at `/visites/*`.
 *
 * Same contract as every other module: one component, relative nested routes,
 * `ModulePageProps` in.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { VisitLobbyPage } from '../pages/visit/Lobby';
import { VisitHoursPage } from '../pages/visit/Hours';
import type { ModulePageProps } from './index';

export function VisitesModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="lobby" replace />} />
      <Route path="lobby" element={<VisitLobbyPage boot={boot} user={user} />} />
      <Route path="hours" element={<VisitHoursPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="lobby" replace />} />
    </Routes>
  );
}
