-- Savings goals: an amount to have in a chosen set of accounts by a date.
--
-- The target is in the base currency (there is one per household). Only the month of
-- `target_date` is used: a goal is due at the start of its month. `return_bps` is the assumed
-- annual growth on the saved balance, in basis points like every other rate.

CREATE TABLE goals (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    target_minor INTEGER NOT NULL CHECK (target_minor > 0),
    target_date TEXT NOT NULL,
    return_bps INTEGER NOT NULL DEFAULT 0 CHECK (return_bps BETWEEN 0 AND 2500),
    sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
) STRICT;

-- Which accounts' balances count as saved toward a goal. Deleting either side drops the link:
-- a deleted account simply stops counting.
CREATE TABLE goal_accounts (
    goal_id INTEGER NOT NULL REFERENCES goals(id) ON DELETE CASCADE,
    account_id INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    PRIMARY KEY (goal_id, account_id)
) STRICT;
CREATE INDEX idx_goal_accounts_account ON goal_accounts(account_id);
