-- Development checkout journal. Inventory is rebuilt from the matching CSV and orders.
CREATE TABLE IF NOT EXISTS pickup_orders (
    catalogue text NOT NULL,
    number bigint NOT NULL,
    pickup text NOT NULL CHECK (pickup IN ('morning','afternoon')),
    receipt jsonb NOT NULL,
    placed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (catalogue, number)
);
