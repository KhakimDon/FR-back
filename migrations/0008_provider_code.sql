-- Map an integration row to its code-side adapter (provider). Display fields
-- (name/logo) stay free-form; provider_code selects the implementation.
ALTER TABLE integrations ADD COLUMN IF NOT EXISTS provider_code TEXT;

-- The seeded Yandex integration maps to the 'yandex' adapter.
UPDATE integrations SET provider_code = 'yandex'
WHERE provider_code IS NULL
  AND (name ILIKE '%yandex%' OR name ILIKE '%яндекс%');
