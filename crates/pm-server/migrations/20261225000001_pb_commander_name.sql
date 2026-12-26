-- The record of a crisis is written in a hurry and corrected afterwards.
--
-- "Déclenché par" is answered today by whoever happened to press the button,
-- read back from the account. But the person who commands a plan blanc is
-- often decided at the PC, on the phone, and the operator who types the
-- trigger is not always the commander named in the minutes. The trigger's
-- own record (`triggered_by`) stays exactly as it is — it is a fact about the
-- session, and rewriting facts is how an audit trail dies. What was missing
-- is a field for the human truth: who is responsible for this plan.
--
-- Free text on purpose. The commander may be on shift from an organisation
-- that has no account in this building, and forcing a foreign key there would
-- either block the honest answer or invite picking a colleague's account to
-- work around it.
ALTER TABLE pb_activations
    ADD COLUMN commander_name text CHECK (length(commander_name) <= 120);
