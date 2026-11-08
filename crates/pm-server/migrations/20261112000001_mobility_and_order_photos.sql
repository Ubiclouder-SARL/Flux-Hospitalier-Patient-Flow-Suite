-- Phase D3 · mobility is a scale, and a maintenance order can carry evidence.
--
-- Mobility was a boolean ("needs a wheelchair") on the transport request and a
-- coarse `autonome` / `dependant` tag on the patient. Neither answers the
-- question a crew actually asks, which is not *whether* the patient sits but
-- *what has to be ready for them*: a walker, a wheelchair, a stretcher, or a
-- full transfer bed. A single ordered level answers it, and because the levels
-- are ordered the equipment requirement is comparable — a stretcher patient
-- cannot go in a vehicle that only carries seated ones.
--
-- The level lives on the patient, because it is a property of the person and
-- every module needs it: admission picks a room, the kitchen learns nothing
-- from it, transport is mostly built on it.
--
-- The transport request keeps its own copy rather than joining through to the
-- patient. A patient's mobility changes — a knee gets operated on, a stroke
-- lands — and the record of what the crew was told to prepare for must not
-- be rewritten afterwards. The request states what was true when it was
-- raised.
--
-- `needs_wheelchair` stays. Dropping it would break every existing reader for
-- no gain; it is now derived from the level rather than typed by hand.

ALTER TABLE patients
    ADD COLUMN IF NOT EXISTS mobility_level text NOT NULL DEFAULT 'autonomous';

ALTER TABLE patients
    DROP CONSTRAINT IF EXISTS patients_mobility_level_check;
ALTER TABLE patients
    ADD CONSTRAINT patients_mobility_level_check CHECK (mobility_level IN
        ('autonomous', 'walking_aid', 'wheelchair', 'stretcher', 'bed_transfer'));

ALTER TABLE transport_requests
    ADD COLUMN IF NOT EXISTS mobility_level text NOT NULL DEFAULT 'autonomous';

ALTER TABLE transport_requests
    DROP CONSTRAINT IF EXISTS transport_requests_mobility_level_check;
ALTER TABLE transport_requests
    ADD CONSTRAINT transport_requests_mobility_level_check CHECK (mobility_level IN
        ('autonomous', 'walking_aid', 'wheelchair', 'stretcher', 'bed_transfer'));

-- Backfill. The wheelchair flag is the strongest signal we have on existing
-- requests; the `dependant` profile tag is the only one on patients.
UPDATE transport_requests
   SET mobility_level = 'wheelchair'
 WHERE needs_wheelchair;

UPDATE patients p
   SET mobility_level = 'wheelchair'
 WHERE EXISTS (
     SELECT 1 FROM patient_profile_tags t
      WHERE t.patient_id = p.id AND t.tag_code = 'dependant'
 );

-- Evidence for maintenance orders.
--
-- A technician reading "the rail is wobbly" in a text field cannot tell a
-- loose screw from a sheared mount. A photo settles it before the trip is
-- made, and settles the argument afterwards. The bytes go on disk beside the
-- database rather than into it: the deployment story for this app is that
-- someone copies one folder onto the ward server, and a folder that holds
-- both the program and its uploads is still one folder to back up. Blobs in
-- Postgres would make every backup carry photographs nobody needs in a
-- restore of the bed state.
--
-- `stored_name` is generated, never derived from the upload, so a filename
-- containing a path separator or a shell metacharacter cannot escape the
-- upload directory.
CREATE TABLE IF NOT EXISTS work_order_photos (
    id             uuid PRIMARY KEY,
    work_order_id  uuid NOT NULL REFERENCES work_orders(id) ON DELETE CASCADE,
    stored_name    text NOT NULL,
    original_name  text NOT NULL,
    content_type   text NOT NULL,
    byte_size      integer NOT NULL,
    width          integer,
    height         integer,
    caption        text,
    uploaded_by    uuid REFERENCES users(id) ON DELETE SET NULL,
    created_at     timestamptz NOT NULL DEFAULT now()
);

CREATE UNIQUE INDEX IF NOT EXISTS work_order_photos_stored_name_key
    ON work_order_photos (stored_name);

CREATE INDEX IF NOT EXISTS idx_work_order_photos_order
    ON work_order_photos (work_order_id, created_at);
