/**
 * The base ladder.
 *
 * Mirrors `pm_core::rules::Role`. Kept in one place because both the module
 * registry and the nav need to compare ranks, and a second copy drifting from
 * the first is how a nav item ends up visible to a role that the server would
 * reject — a button that only ever errors is worse than no button.
 */
export const RANK: Record<string, number> = {
  viewer: 0,
  unit_coordinator: 1,
  bed_manager: 2,
  admin: 3,
};

/** Does `role` sit at or above `min`? Unknown roles rank lowest. */
export function atLeast(role: string, min: string): boolean {
  return (RANK[role] ?? -1) >= (RANK[min] ?? 0);
}
