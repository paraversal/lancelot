-- Lancelot event file, schema version 3: fees on ticket income as a budget estimate
-- (docs/plans/payment-methods.md, Planning).
--
-- A budget line on the ticket fees category can plan its fees from the ticket income lines
-- instead of an amount. Such a line stores amount 0, so the estimate check keeps holding.

ALTER TABLE budget_line ADD COLUMN ticket_fees INTEGER NOT NULL DEFAULT 0
  CHECK (ticket_fees IN (0,1));        -- the estimate is the fees on ticket income (R-BUD-1)
