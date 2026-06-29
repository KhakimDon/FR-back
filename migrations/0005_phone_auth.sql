-- Switch auth identifier from email to phone.
-- Registration now takes name + phone + password; login uses phone + password.

-- email is no longer required (kept as an optional profile field).
ALTER TABLE users ALTER COLUMN email DROP NOT NULL;

-- phone becomes the unique login identifier (unique only when present).
CREATE UNIQUE INDEX IF NOT EXISTS uq_users_phone ON users (phone) WHERE phone IS NOT NULL;
