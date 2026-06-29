-- Taxi/service integrations (Yandex first; more added later).
CREATE TABLE IF NOT EXISTS integrations (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name       TEXT        NOT NULL,
    logo_url   TEXT,
    enabled    BOOLEAN     NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Seed Yandex as the first integration (only if the table is empty).
INSERT INTO integrations (name, logo_url, enabled)
SELECT 'Яндекс.Такси', 'https://taxi.yandex.ru/favicon.ico', true
WHERE NOT EXISTS (SELECT 1 FROM integrations);
