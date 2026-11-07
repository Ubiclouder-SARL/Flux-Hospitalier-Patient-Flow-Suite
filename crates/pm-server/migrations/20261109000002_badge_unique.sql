-- C6 follow-up · a visitor badge has to identify one party and no other.
--
-- The code was originally sliced from the *head* of the visit uuid. These
-- are v7 — time-ordered — so the head is the millisecond the row was
-- created. Every visit registered in the same few minutes shares it: a
-- live ward had twelve parties all handed the same badge. Slicing the head
-- of a time-ordered identifier is a collision generator wearing the cost
-- of a free uniqueness check.
--
-- The tail is the random part, so that is what goes on the badge, and the
-- index below makes the database refuse a second live copy rather than
-- trusting the generator.
--
-- Partial on `status = 'present'` because a badge is retired when the
-- party walks out: the code a family wore last Tuesday is not theirs this
-- Tuesday, and there is no reason it cannot go to someone else. Making it
-- unique over all history would also mean a departed row can never be
-- cleaned up without taking the index down.

-- Repair the codes already handed out under the head-slice rule before the
-- index can exist over them.
UPDATE visits
   SET badge_code = 'V' || upper(right(replace(id::text, '-', ''), 8))
 WHERE badge_code IS NOT NULL
   AND status = 'present';

CREATE UNIQUE INDEX IF NOT EXISTS visits_badge_live
    ON visits (badge_code)
    WHERE badge_code IS NOT NULL AND status = 'present';
