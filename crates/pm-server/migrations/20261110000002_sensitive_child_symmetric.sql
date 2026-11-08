-- Make the behavioural-risk / child rule symmetric.

-- The default matrix set `comportement_sensitive -> enfant_accompagne` as a
-- block but never the reverse, so a sensitive patient could be placed into a
-- room holding a child while a child could not be placed into a room holding
-- a sensitive patient. Same risk, two answers.
--
-- The previous migration tried to floor both directions; the UPDATE for the
-- reverse matched zero rows because no rule existed there. This adds the rule
-- and then floors it.

INSERT INTO profile_compatibility (existing_tag, incoming_tag, verdict, hard)
VALUES ('enfant_accompagne', 'comportement_sensitive', 'block', true)
ON CONFLICT (existing_tag, incoming_tag)
    DO UPDATE SET verdict = 'block', hard = true;
