-- Lancelot event file, schema version 4: suppliers and unpaid invoices.
--
-- A supplier is an account the event can owe money to, like a person, but outside the People
-- list and the payout list. An expense paid by a supplier is an invoice not paid yet; paying it
-- settles the supplier's balance. The person table keeps the bank details of suppliers too.
-- Runs with foreign keys off; they are checked before the commit.

CREATE TABLE account_v4 (
  id    INTEGER PRIMARY KEY,
  kind  TEXT NOT NULL CHECK (kind IN ('asset','person','supplier','income','expense','opening')),
  name  TEXT NOT NULL,
  role  TEXT UNIQUE CHECK (role IN ('tickets','ticket_fees','ticket_refunds')),
  asset_type TEXT CHECK (asset_type IN ('bank','cash')),   -- set exactly for assets
  net_movement INTEGER NOT NULL DEFAULT 0 CHECK (net_movement IN (0,1)),  -- R-ISO-2: only an asset
  cost_centre_id INTEGER REFERENCES cost_centre(id),       -- what a new line of this category starts with
  CHECK ((kind = 'asset') = (asset_type IS NOT NULL)),
  CHECK (kind = 'asset' OR net_movement = 0)
) STRICT;
INSERT INTO account_v4
  SELECT id, kind, name, role, asset_type, net_movement, cost_centre_id FROM account;
DROP TABLE account;
ALTER TABLE account_v4 RENAME TO account;

ALTER TABLE txn ADD COLUMN due_on TEXT;  -- ISO date: when an invoice from a supplier is due
