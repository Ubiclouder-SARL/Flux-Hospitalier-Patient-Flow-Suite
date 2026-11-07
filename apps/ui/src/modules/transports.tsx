/**
 * The Transports module's route group, mounted at `/transports/*`.
 *
 * Same contract as every other module: one component, relative nested routes,
 * `ModulePageProps` in.
 */
import { Navigate, Route, Routes } from 'react-router-dom';
import { TransportQueuePage } from '../pages/transport/Queue';
import { TransportSchedulePage } from '../pages/transport/Schedule';
import { TransportFleetPage } from '../pages/transport/Fleet';
import type { ModulePageProps } from './index';

export function TransportsModule({ boot, user }: ModulePageProps) {
  return (
    <Routes>
      <Route index element={<Navigate to="queue" replace />} />
      <Route path="queue" element={<TransportQueuePage boot={boot} user={user} />} />
      <Route path="schedule" element={<TransportSchedulePage boot={boot} user={user} />} />
      <Route path="fleet" element={<TransportFleetPage boot={boot} user={user} />} />
      <Route path="*" element={<Navigate to="queue" replace />} />
    </Routes>
  );
}
