-- Persisted OAuth tokens per provider (Uklon rotates its refresh_token, so we
-- must remember the latest one across restarts). Yandex doesn't use this.
CREATE TABLE IF NOT EXISTS provider_tokens (
    provider      TEXT PRIMARY KEY,
    access_token  TEXT,
    refresh_token TEXT,
    expires_at    TIMESTAMPTZ,
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
