BEGIN;
CREATE TABLE IF NOT EXISTS storefront_identity (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    id uuid UNIQUE NOT NULL DEFAULT gen_random_uuid()
);
ALTER TABLE pickup_orders ADD COLUMN IF NOT EXISTS store_id uuid REFERENCES storefront_identity(id);
CREATE UNIQUE INDEX IF NOT EXISTS pickup_store_number ON pickup_orders(store_id, number);
-- Only the first open adopts a legacy history. Never merge other catalogues.
WITH created AS (
    INSERT INTO storefront_identity DEFAULT VALUES ON CONFLICT DO NOTHING RETURNING id
)
UPDATE pickup_orders SET store_id = created.id FROM created WHERE catalogue = :'catalogue';
DO $$
BEGIN
    IF EXISTS (SELECT FROM pickup_orders) AND NOT EXISTS (
        SELECT FROM pickup_orders WHERE store_id IS NOT NULL
    ) THEN
        RAISE EXCEPTION 'Restore the exact catalogue for the legacy history before upgrading';
    END IF;
END $$;
COMMIT;
SELECT id FROM storefront_identity;
