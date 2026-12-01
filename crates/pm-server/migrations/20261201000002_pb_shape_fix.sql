-- Relax the PB-code shape constraint.
--
-- The first cut read `(identity_status = 'pb') = (pb_code IS NOT NULL)`, which
-- is right about the pool and wrong about the aftermath: a reconciled patient
-- KEEPS their PB code as history (it is what `birth_name` is made of), yet is
-- no longer `pb`. The old constraint forbade exactly that, so approving a
-- recoupement correction blew up on the identity_status flip.
--
-- The invariant we actually want: a pb_code only ever belongs to someone who
-- was a PB victim — still `pb`, or `reconciled`. A `regular` patient never
-- carries one.
ALTER TABLE patients DROP CONSTRAINT IF EXISTS patients_pb_code_shape;
ALTER TABLE patients
    ADD CONSTRAINT patients_pb_code_shape
        CHECK (pb_code IS NULL OR identity_status IN ('pb', 'reconciled'));
