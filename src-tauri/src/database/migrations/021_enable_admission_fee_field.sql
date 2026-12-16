-- Backfill the newly introduced admission_fee field into existing saved member
-- form visibility lists so upgraded installations do not hide the Admission Fee
-- input immediately after loading saved settings. Users can still toggle it off
-- afterwards in Settings -> Member Form.
UPDATE settings
SET value = json_insert(value, '$[#]', 'admission_fee')
WHERE key = 'member_form_visible_fields'
  AND json_valid(value)
  AND json_type(value) = 'array'
  AND NOT EXISTS (
    SELECT 1 FROM json_each(settings.value) WHERE json_each.value = 'admission_fee'
  );
