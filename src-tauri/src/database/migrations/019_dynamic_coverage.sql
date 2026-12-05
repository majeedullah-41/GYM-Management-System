-- Dynamic coverage + billing timing.
--
-- Runs with PRAGMA foreign_keys = OFF (see migrations/mod.rs) because
-- monthly_membership_bills is rebuilt to:
--   1. add coverage_kind ('cycle' | 'custom'),
--   2. relax the billing_period length CHECK so custom windows are allowed,
--   3. replace the UNIQUE(membership_id, billing_period) and the unique
--      (membership_id, period_start) index with UNIQUE(membership_id,
--      period_start, period_end) so arbitrary coverage windows can coexist.
--
-- Existing rows are copied verbatim and tagged coverage_kind = 'cycle'.

CREATE TABLE monthly_membership_bills_new (
    id                 TEXT PRIMARY KEY NOT NULL,
    membership_id      TEXT NOT NULL,
    member_id          TEXT NOT NULL,
    membership_plan_id TEXT NOT NULL,
    billing_period     TEXT NOT NULL,
    period_start       TEXT NOT NULL,
    period_end         TEXT NOT NULL,
    due_date           TEXT NOT NULL,
    expected_amount    INTEGER NOT NULL CHECK (expected_amount >= 0),
    paid_amount        INTEGER NOT NULL DEFAULT 0 CHECK (paid_amount >= 0 AND paid_amount <= expected_amount),
    discount_amount    INTEGER NOT NULL DEFAULT 0,
    status             TEXT NOT NULL CHECK (status IN ('CURRENT', 'DUE', 'PARTIALLY_PAID', 'PAID')),
    coverage_kind      TEXT NOT NULL DEFAULT 'cycle' CHECK (coverage_kind IN ('cycle', 'custom')),
    created_at         TEXT NOT NULL,
    updated_at         TEXT NOT NULL,
    FOREIGN KEY (membership_id) REFERENCES memberships(id) ON DELETE RESTRICT,
    FOREIGN KEY (member_id) REFERENCES members(id) ON DELETE RESTRICT,
    FOREIGN KEY (membership_plan_id) REFERENCES membership_plans(id) ON DELETE RESTRICT,
    UNIQUE (membership_id, period_start, period_end)
);

INSERT INTO monthly_membership_bills_new (
    id, membership_id, member_id, membership_plan_id, billing_period,
    period_start, period_end, due_date, expected_amount, paid_amount,
    discount_amount, status, coverage_kind, created_at, updated_at
)
SELECT id, membership_id, member_id, membership_plan_id, billing_period,
    period_start, period_end, due_date, expected_amount, paid_amount,
    discount_amount, status, 'cycle', created_at, updated_at
FROM monthly_membership_bills;

DROP TABLE monthly_membership_bills;
ALTER TABLE monthly_membership_bills_new RENAME TO monthly_membership_bills;

CREATE INDEX IF NOT EXISTS idx_monthly_bills_member_history
    ON monthly_membership_bills(member_id, billing_period DESC);
CREATE INDEX IF NOT EXISTS idx_monthly_bills_period
    ON monthly_membership_bills(billing_period, status);
CREATE INDEX IF NOT EXISTS idx_monthly_bills_outstanding
    ON monthly_membership_bills(member_id, paid_amount, expected_amount);
CREATE INDEX IF NOT EXISTS idx_monthly_bills_period_start
    ON monthly_membership_bills(member_id, period_start DESC);
CREATE INDEX IF NOT EXISTS idx_monthly_bills_membership_start
    ON monthly_membership_bills(membership_id, period_start);
