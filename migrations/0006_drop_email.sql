-- Users no longer have an email. Phone is the only identifier.
ALTER TABLE users DROP COLUMN IF EXISTS email;
