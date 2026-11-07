/**
 * Shared bits for the catering screens.
 *
 * The meal clock is hospital-local on purpose. A ward opens this screen at
 * 10:50 local and should land on lunch; if the server's clock were UTC the
 * screen would default to breakfast for half the day and someone would order
 * the wrong meal believing they had ordered the right one.
 */
import type { Meal } from '../../types';
import { hospitalClock } from '../../hospitalTime';

export const MEALS: Meal[] = ['breakfast', 'lunch', 'dinner', 'supper'];

// The zone arithmetic lives in `hospitalTime.ts` now, because the services
// screens need the same clock. Re-exported so the catering screens keep
// importing it from where they always have.
export { hospitalClock };

/**
 * Which meal the screen opens on: the next one still worth ordering.
 *
 * The cutoffs are the service's, not the eating's — at 13:30 lunch is still
 * the meal in flight, and at 19:30 supper is what the kitchen is finishing.
 */
export function defaultMeal(hour: number): Meal {
  if (hour < 9) return 'breakfast';
  if (hour < 14) return 'lunch';
  if (hour < 19) return 'dinner';
  return 'supper';
}
