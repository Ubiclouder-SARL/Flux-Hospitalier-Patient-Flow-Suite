/**
 * The Services module's route group, mounted at `/services/*`.
 *
 * Same contract as every other module: one component, relative nested routes,
 * `ModulePageProps` in.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { ServiceBookingsPage } from '../pages/service/Bookings';
import { ServicePlanningPage } from '../pages/service/Planning';
import { ServiceProvidersPage } from '../pages/service/Providers';
import { ServiceRentalsPage } from '../pages/service/Rentals';
import { ServiceCatalogPage } from '../pages/service/Catalog';
import type { ModulePageProps } from './index';

export function ServicesModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="bookings" replace />} />
      <Route path="bookings" element={<ServiceBookingsPage boot={boot} user={user} />} />
      <Route path="planning" element={<ServicePlanningPage boot={boot} user={user} />} />
      <Route path="providers" element={<ServiceProvidersPage boot={boot} user={user} />} />
      <Route path="rentals" element={<ServiceRentalsPage boot={boot} user={user} />} />
      <Route path="catalog" element={<ServiceCatalogPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="bookings" replace />} />
    </Routes>
  );
}
