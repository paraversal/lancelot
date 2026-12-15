-- Lancelot event file, schema version 2: payment methods (docs/plans/payment-methods.md).
--
-- Fees move from tiers to payment methods. Every distinct tier fee becomes a method charged per
-- ticket, so every figure stays what it was. Ticket income is generated per method instead of
-- per tier: the entries of a method's tiers are merged into its first one, with their
-- receipts. Runs with foreign keys off; they are checked before the commit.

CREATE TABLE payment_method (          -- how tickets are paid, and what it costs
  id          INTEGER PRIMARY KEY,
  name        TEXT NOT NULL,
  fixed       INTEGER NOT NULL CHECK (fixed >= 0),
  fee_bp      INTEGER NOT NULL CHECK (fee_bp >= 0 AND fee_bp < 10000),
  charged_per TEXT NOT NULL CHECK (charged_per IN ('order','ticket')),
  account_id  INTEGER REFERENCES account(id),     -- where its money from the sheet arrives
  planned_bp  INTEGER NOT NULL CHECK (planned_bp BETWEEN 0 AND 10000)  -- planning data only
) STRICT;

CREATE TABLE payment_method_alias (    -- what the sheet's payment column writes for it
  method_id INTEGER NOT NULL REFERENCES payment_method(id) ON DELETE CASCADE,
  position  INTEGER NOT NULL,
  alias     TEXT NOT NULL,
  PRIMARY KEY (method_id, position)
) STRICT;

-- One method per distinct tier fee, numbered in the order of the tiers.
CREATE TEMP TABLE m2_fee AS
  SELECT ROW_NUMBER() OVER (ORDER BY MIN(id)) AS method_id, fee_bp
  FROM ticket_tier GROUP BY fee_bp;

INSERT INTO payment_method (id, name, fixed, fee_bp, charged_per, account_id, planned_bp)
  SELECT method_id,
         CASE WHEN (SELECT COUNT(*) FROM m2_fee) = 1 THEN 'Default'
              WHEN fee_bp = 0 THEN 'No fee'
              ELSE 'Fee ' || (fee_bp / 100)
                   || CASE WHEN fee_bp % 100 = 0 THEN ''
                           WHEN fee_bp % 10 = 0 THEN ',' || (fee_bp % 100 / 10)
                           ELSE ',' || printf('%02d', fee_bp % 100) END
                   || ' %'
         END,
         0, fee_bp,
         CASE WHEN fee_bp = 0 THEN 'order' ELSE 'ticket' END,
         (SELECT ticket_account_id FROM event),
         10000 / (SELECT COUNT(*) FROM m2_fee)
  FROM m2_fee;

-- An event with tickets and no tiers yet starts with a method without fees.
INSERT INTO payment_method (id, name, fixed, fee_bp, charged_per, account_id, planned_bp)
  SELECT 1, 'Default', 0, 0, 'order', ticket_account_id, 0 FROM event
  WHERE tickets_enabled = 1 AND NOT EXISTS (SELECT 1 FROM m2_fee);

-- Manual sales had no fee, and keep none.
INSERT INTO payment_method (id, name, fixed, fee_bp, charged_per, account_id, planned_bp)
  SELECT (SELECT COUNT(*) FROM payment_method) + 1, 'No fee', 0, 0, 'order', NULL, 0
  WHERE EXISTS (SELECT 1 FROM ticket_manual_sale)
    AND NOT EXISTS (SELECT 1 FROM payment_method WHERE fee_bp = 0);

INSERT INTO meta (key, value)
  SELECT 'next_method_id', CAST(COALESCE(MAX(id), 0) + 1 AS TEXT) FROM payment_method;

-- The event: the default method and the shop fee instead of the ticket account.
CREATE TABLE event_v2 (                -- exactly one row
  id          INTEGER PRIMARY KEY CHECK (id = 1),
  name        TEXT NOT NULL,
  currency    TEXT NOT NULL,           -- ISO 4217; set when the event is created and never changed
  starts_on   TEXT,                    -- ISO date
  ends_on     TEXT,
  location    TEXT,
  notes       TEXT,
  closed_at   TEXT,                    -- RFC 3339 UTC; set while the event is closed
  default_reimbursement_account_id INTEGER NOT NULL REFERENCES account(id),
  closing_overrides TEXT NOT NULL DEFAULT '[]',  -- JSON
  tickets_enabled     INTEGER NOT NULL DEFAULT 1 CHECK (tickets_enabled IN (0,1)),
  default_method_id   INTEGER REFERENCES payment_method(id),  -- set exactly while tickets are on
  shop_fixed          INTEGER NOT NULL DEFAULT 0 CHECK (shop_fixed >= 0),
  shop_fee_bp         INTEGER NOT NULL DEFAULT 0 CHECK (shop_fee_bp >= 0 AND shop_fee_bp < 10000),
  planned_order_size  INTEGER NOT NULL DEFAULT 100 CHECK (planned_order_size >= 100)  -- hundredths
) STRICT;
INSERT INTO event_v2
  SELECT id, name, currency, starts_on, ends_on, location, notes, closed_at,
         default_reimbursement_account_id, closing_overrides, tickets_enabled,
         CASE WHEN tickets_enabled = 1 THEN (SELECT MIN(id) FROM payment_method) END,
         0, 0, 100
  FROM event;
DROP TABLE event;
ALTER TABLE event_v2 RENAME TO event;

-- Imported tickets keep the method of their tier's fee.
CREATE TABLE ticket_import_row_v2 (    -- tickets per order and tier; order IDs only (R-TKT-18)
  import_id INTEGER NOT NULL REFERENCES ticket_import(id) ON DELETE CASCADE,
  order_id  TEXT NOT NULL,
  tier_id   INTEGER NOT NULL REFERENCES ticket_tier(id),
  method_id INTEGER NOT NULL REFERENCES payment_method(id),  -- the same for all of an order
  count     INTEGER NOT NULL CHECK (count > 0),
  PRIMARY KEY (import_id, order_id, tier_id)
) STRICT;
INSERT INTO ticket_import_row_v2
  SELECT r.import_id, r.order_id, r.tier_id, f.method_id, r.count
  FROM ticket_import_row r
  JOIN ticket_tier t ON t.id = r.tier_id
  JOIN m2_fee f ON f.fee_bp = t.fee_bp;
DROP TABLE ticket_import_row;
ALTER TABLE ticket_import_row_v2 RENAME TO ticket_import_row;

CREATE TABLE ticket_manual_sale_v2 (   -- R-TKT-7
  id        INTEGER PRIMARY KEY,
  tier_id   INTEGER NOT NULL REFERENCES ticket_tier(id),
  count     INTEGER NOT NULL CHECK (count > 0),
  method_id INTEGER NOT NULL REFERENCES payment_method(id),  -- its fee; the money goes to the destination
  destination_id INTEGER NOT NULL REFERENCES account(id),  -- an asset or a person
  date      TEXT NOT NULL,
  reference TEXT
) STRICT;
INSERT INTO ticket_manual_sale_v2
  SELECT id, tier_id, count, (SELECT MIN(id) FROM payment_method WHERE fee_bp = 0),
         destination_id, date, reference
  FROM ticket_manual_sale;
DROP TABLE ticket_manual_sale;
ALTER TABLE ticket_manual_sale_v2 RENAME TO ticket_manual_sale;

-- The income of the sheet, one entry per method: the first entry of its tiers takes the lines
-- of all of them, summed per account, and their receipts.
CREATE TEMP TABLE m2_txn AS
  SELECT t.id AS txn_id, f.method_id
  FROM txn t
  JOIN ticket_tier tt ON tt.id = t.origin_id
  JOIN m2_fee f ON f.fee_bp = tt.fee_bp
  WHERE t.origin = 'ticket_import';

CREATE TEMP TABLE m2_kept AS
  SELECT m.method_id, MIN(m.txn_id) AS txn_id,
         group_concat(t.description, ', ' ORDER BY t.origin_id)
           || CASE WHEN (SELECT COUNT(*) FROM payment_method) > 1
                   THEN ' · ' || (SELECT name FROM payment_method WHERE id = m.method_id)
                   ELSE '' END AS description
  FROM m2_txn m JOIN txn t ON t.id = m.txn_id
  GROUP BY m.method_id;

CREATE TEMP TABLE m2_line AS
  SELECT k.txn_id, l.account_id, SUM(l.amount) AS amount, MIN(l.position) AS position
  FROM m2_txn m
  JOIN m2_kept k ON k.method_id = m.method_id
  JOIN line l ON l.txn_id = m.txn_id
  GROUP BY k.txn_id, l.account_id;

UPDATE attachment
  SET txn_id = (SELECT k.txn_id FROM m2_txn m JOIN m2_kept k ON k.method_id = m.method_id
                WHERE m.txn_id = attachment.txn_id)
  WHERE txn_id IN (SELECT txn_id FROM m2_txn);

DELETE FROM line WHERE txn_id IN (SELECT txn_id FROM m2_txn);
DELETE FROM txn
  WHERE id IN (SELECT txn_id FROM m2_txn) AND id NOT IN (SELECT txn_id FROM m2_kept);

INSERT INTO line (txn_id, position, account_id, amount)
  SELECT txn_id, ROW_NUMBER() OVER (PARTITION BY txn_id ORDER BY position, account_id) - 1,
         account_id, amount
  FROM m2_line WHERE amount <> 0;

-- Through negative ids, so a method id never meets a tier id that is still there.
UPDATE txn
  SET origin_id = -(SELECT method_id FROM m2_kept WHERE m2_kept.txn_id = txn.id),
      description = (SELECT description FROM m2_kept WHERE m2_kept.txn_id = txn.id)
  WHERE id IN (SELECT txn_id FROM m2_kept);
UPDATE txn SET origin_id = -origin_id WHERE origin = 'ticket_import';

ALTER TABLE ticket_tier DROP COLUMN fee_bp;

DROP TABLE m2_line;
DROP TABLE m2_kept;
DROP TABLE m2_txn;
DROP TABLE m2_fee;
