/**
 * The Hygiène module's route group, mounted at `/hygiene/*`.
 *
 * Same shape as every other module: one component, relative nested routes, the
 * shared `ModulePageProps` in. Nothing here knows about the platform beyond
 * that contract.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { HkRoundsPage } from '../pages/hk/Rounds';
import { HkStatusPage } from '../pages/hk/Status';
import type { ModulePageProps } from './index';

export function HygieneModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="rounds" replace />} />
      <Route path="rounds" element={<HkRoundsPage boot={boot} user={user} />} />
      <Route path="board" element={<HkStatusPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="rounds" replace />} />
    </Routes>
  );
}
