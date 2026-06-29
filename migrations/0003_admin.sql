-- admin/demo: store phone and the plain-text password alongside the argon2 hash.
-- NOTE: plain-text password storage is for this local demo's admin panel only.

ALTER TABLE users ADD COLUMN IF NOT EXISTS phone          TEXT;
ALTER TABLE users ADD COLUMN IF NOT EXISTS password_plain TEXT;
