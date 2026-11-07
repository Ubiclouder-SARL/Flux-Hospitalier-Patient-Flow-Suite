/**
 * The Repas module's route group, mounted at `/repas/*`.
 *
 * Same contract as every other module: one component, relative nested routes,
 * `ModulePageProps` in.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { MealOrdersPage } from '../pages/meal/Orders';
import { MealKitchenPage } from '../pages/meal/Kitchen';
import { MealMenusPage } from '../pages/meal/Menus';
import type { ModulePageProps } from './index';

export function RepasModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="orders" replace />} />
      <Route path="orders" element={<MealOrdersPage boot={boot} user={user} />} />
      <Route path="kitchen" element={<MealKitchenPage boot={boot} user={user} />} />
      <Route path="menus" element={<MealMenusPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="orders" replace />} />
    </Routes>
  );
}
