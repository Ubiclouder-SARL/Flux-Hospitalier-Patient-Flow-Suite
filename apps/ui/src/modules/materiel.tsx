/**
 * The Matériel module's route group, mounted at `/materiel/*`.
 *
 * Same contract as every other module: one component, relative nested routes,
 * `ModulePageProps` in.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { AssetWorkordersPage } from '../pages/asset/Workorders';
import { AssetRegisterPage } from '../pages/asset/Register';
import { AssetPlansPage } from '../pages/asset/Plans';
import type { ModulePageProps } from './index';

export function MaterielModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="workorders" replace />} />
      <Route path="workorders" element={<AssetWorkordersPage boot={boot} user={user} />} />
      <Route path="assets" element={<AssetRegisterPage boot={boot} user={user} />} />
      <Route path="plans" element={<AssetPlansPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="workorders" replace />} />
    </Routes>
  );
}
