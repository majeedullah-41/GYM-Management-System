-- Persist canonical request fingerprint alongside idempotency_key so retries
-- stay accurate across flow types, note edits, bill settlement, and voids.
ALTER TABLE payments ADD COLUMN idempotency_fingerprint TEXT;
