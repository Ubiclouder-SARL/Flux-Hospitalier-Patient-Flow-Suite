/**
 * Hospital-local time.
 *
 * Every clock in this app reads the zone the hospital is in, not the browser's
 * and not the server's. A ward opens a screen at 10:50 local and should act
 * on 10:50; if the screen showed 09:50 because the box is a UTC VM, someone
 * books the hairdresser for what they believe is an hour away and the
 * provider arrives to an empty room.
 *
 * `Intl` does the arithmetic rather than us hand-rolling offsets, which is
 * the only way a hospital that crosses a DST boundary agrees with the
 * kitchen's own clock on the last Sunday of October.
 */

/** The wall clock where the hospital actually is. */
export function hospitalClock(tz?: string): {
  date: string;
  hour: number;
  /** Monday = 0, the convention the visiting-hours API exposes. */
  weekdayMonday0: number;
} {
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: tz || 'UTC',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    weekday: 'short',
    hour12: false,
  }).formatToParts(new Date());
  const get = (type: string) => parts.find((p) => p.type === type)?.value ?? '';
  const weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  return {
    date: `${get('year')}-${get('month')}-${get('day')}`,
    hour: Number.parseInt(get('hour'), 10) % 24,
    weekdayMonday0: Math.max(0, weekdays.indexOf(get('weekday'))),
  };
}

/**
 * Turn a date and a wall-clock time the operator picked into the UTC instant
 * at which the hospital's clock reads that time.
 *
 * The operator thinks in local time and the API stores UTC, so the
 * conversion has to happen somewhere — and it has to happen here, with the
 * zone named, rather than by trusting the browser's zone. A dispatcher
 * filling this in from home on a laptop in another zone would otherwise
 * book every appointment an hour or six out, silently.
 *
 * The trick is to guess the instant as if the picked time were UTC, read
 * what the hospital's clock shows at that guess, and shift by the
 * difference.
 */
export function zonedIso(date: string, time: string, tz?: string): string {
  const full = `${date}T${time.length === 5 ? `${time}:00` : time}`;
  const guess = Date.parse(`${full}Z`);
  if (Number.isNaN(guess)) {
    throw new Error(`"${date} ${time}" is not a date and time`);
  }
  if (!tz) return new Date(guess).toISOString();

  // The wall reading has to be rebuilt from the parts rather than
  // `Date.parse(toLocaleString(...))`. Parsing that string resolves it
  // against the *browser's* zone, so when the browser and the hospital are
  // the same zone the two errors cancel and the correction silently becomes
  // zero — the appointment lands an hour out and nothing looks wrong.
  const parts = new Intl.DateTimeFormat('en-CA', {
    timeZone: tz,
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  }).formatToParts(new Date(guess));
  const get = (type: string) => parts.find((p) => p.type === type)?.value ?? '0';
  const wallAtGuess = Date.parse(
    `${get('year')}-${get('month')}-${get('day')}T${get('hour')}:${get('minute')}:${get('second')}Z`,
  );
  return new Date(guess - (wallAtGuess - guess)).toISOString();
}

/** The hospital-local "HH:00" bucket an instant falls into. */
export function hourInZone(iso: string, tz?: string): string {
  const h = new Intl.DateTimeFormat('en-GB', {
    timeZone: tz || 'UTC',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(new Date(iso));
  return `${h.slice(0, 2)}:00`;
}

/** The hospital-local "HH:MM" for an instant. */
export function timeInZone(iso: string, tz?: string): string {
  return new Intl.DateTimeFormat('en-GB', {
    timeZone: tz || 'UTC',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(new Date(iso));
}
