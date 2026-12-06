-- The crisis target unit shipped as a placeholder: code `U33`, name
-- "Unité 33 / ARH". It is a real unit now — "Accueil renforcé hospitalier",
-- code `ARH`, in line with CAR / CHIR / PED / PSY.
--
-- The row keeps its id. `units.id` is referenced by twenty-one foreign keys
-- across the schema and every one of them is NO ACTION on update, so moving the
-- id would mean rewriting rooms, stays, bed requests, round stops, assets,
-- visits and the plan-blanc tables by hand. A rename moves the code and the
-- name; it does not move the row.
--
-- The NOT EXISTS guard makes this a no-op where ARH is already present. A fresh
-- database seeds the new code directly and never had a U33 to rename.
UPDATE units
   SET code = 'ARH',
       name = 'Accueil renforcé hospitalier'
 WHERE code = 'U33'
   AND NOT EXISTS (SELECT 1 FROM units existing WHERE existing.code = 'ARH');

-- Room and bed labels are built from the unit code — U33900, U33900A — so the
-- old code keeps printing on every bed card, wall screen and printed sheet until
-- it is rewritten here. Ids stay put for the reason given above.
UPDATE rooms
   SET label = 'ARH' || substring(label FROM 4)
 WHERE label LIKE 'U33%'
   AND unit_id = (SELECT id FROM units WHERE code = 'ARH');

UPDATE beds b
   SET label = 'ARH' || substring(b.label FROM 4)
  FROM rooms r
 WHERE b.room_id = r.id
   AND b.label LIKE 'U33%'
   AND r.unit_id = (SELECT id FROM units WHERE code = 'ARH');

-- `pb_triage_records` stores the destination name next to its id. That label is
-- what the triage and supervision screens print, so a rename stopping at the
-- units table would leave every recorded routing decision reading
-- "Unité 33 / ARH" forever.
UPDATE pb_triage_records
   SET target_unit_label = 'Accueil renforcé hospitalier'
 WHERE target_unit_label = 'Unité 33 / ARH';

-- Same reasoning for the surge snapshot of a bed's identity.
UPDATE pb_opened_beds
   SET bed_label = 'ARH' || substring(bed_label FROM 4)
 WHERE bed_label LIKE 'U33%';
