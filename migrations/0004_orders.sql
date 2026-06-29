-- Order history stored in OUR platform (not fetched from Yandex).
-- One row per order draft/commit; cancellation flips status to 'cancelled'.

CREATE TABLE IF NOT EXISTS orders (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID        NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    order_ref    TEXT,                       -- Yandex order id (if any)
    status       TEXT        NOT NULL DEFAULT 'draft',  -- draft | committed | cancelled
    class        TEXT,
    payment_type TEXT,
    offer        TEXT,
    route        JSONB       NOT NULL DEFAULT '[]'::jsonb,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_orders_user ON orders (user_id);
CREATE INDEX IF NOT EXISTS idx_orders_ref ON orders (order_ref);
