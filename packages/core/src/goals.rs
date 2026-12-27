//! Savings goals: an amount to have in a chosen set of accounts by a date, and the arithmetic
//! that turns one into "this is what has to be left over each month".
//!
//! A goal is measured on two different quantities, and the split is deliberate:
//!
//! * **how much is saved** is the summed balance of the accounts the goal counts — the same
//!   point-in-time valuation the net-worth series uses, restricted to those accounts;
//! * **what was left over** in a month is the household's cash in minus cash out, the figure
//!   the Money flow card already shows. It is not filtered by the goal's accounts, because the
//!   question it answers is "did we save enough this month", and that is a property of the
//!   household's cashflow rather than of any one pot it landed in.
//!
//! "Needed" is always recalculated from the balance the month *opened* with, so a short month
//! raises the next month's figure rather than accruing as a separate debt — the target date and
//! amount are the commitment, the monthly figure is just the current route to them.

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::{AppError, AppResult};
use crate::iso_date::IsoDate;
use crate::money::Money;

/// The longest goal name accepted. A name is a card heading, not a note.
pub const MAX_GOAL_NAME_LEN: usize = 100;

/// Highest assumed annual return a goal may carry, in basis points (25%). Anything above it is
/// a typo for a percentage written as basis points rather than a plan.
pub const MAX_RETURN_BPS: i64 = 25_00;

/// How far [`months_to_reach`] looks before answering "never": a century, which no household
/// goal outlives.
pub const MAX_PROJECTION_MONTHS: u32 = 1200;

/// A savings goal.
#[derive(Debug, Serialize, ToSchema, Clone, PartialEq, Eq)]
pub struct Goal {
    pub id: i64,
    pub name: String,
    /// Amount to reach, in minor units of the base currency.
    pub target_minor: i64,
    /// When it should be reached (ISO-8601). Only the month matters: the goal is due at the
    /// start of that month, so a March target needs the money by the end of February.
    pub target_date: String,
    /// Expected annual growth on the saved balance, in basis points (`500` = 5%). Zero for a
    /// goal held in cash.
    pub return_bps: i64,
    /// The accounts whose balances count as saved toward it.
    pub account_ids: Vec<i64>,
    pub sort_order: i64,
    pub created_at: String,
    pub updated_at: String,
}

/// Body of `POST /api/goals` and `PUT /api/goals/{id}`.
#[derive(Debug, Deserialize, ToSchema, Clone)]
pub struct SaveGoal {
    pub name: String,
    #[schema(value_type = i64)]
    pub target_minor: Money,
    #[schema(value_type = String)]
    pub target_date: IsoDate,
    #[serde(default)]
    pub return_bps: i64,
    pub account_ids: Vec<i64>,
    #[serde(default)]
    pub sort_order: i64,
}

impl SaveGoal {
    /// Everything that can be checked without the database. Unknown account ids are left to
    /// the foreign key, which knows which ones exist.
    pub fn validate(&self) -> AppResult<()> {
        let mut problems = Vec::new();
        let name = self.name.trim();
        if name.is_empty() {
            problems.push("name is required".to_string());
        } else if name.chars().count() > MAX_GOAL_NAME_LEN {
            problems.push(format!(
                "name is longer than {MAX_GOAL_NAME_LEN} characters"
            ));
        }
        if i64::from(self.target_minor) <= 0 {
            problems.push("target_minor must be more than zero".to_string());
        }
        if !(0..=MAX_RETURN_BPS).contains(&self.return_bps) {
            problems.push(format!(
                "return_bps must be between 0 and {MAX_RETURN_BPS} (0% to 25% a year)"
            ));
        }
        if self.account_ids.is_empty() {
            problems.push("choose at least one account to count toward the goal".to_string());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(AppError::validation(problems.join("; ")))
        }
    }
}

/// One month of a goal's history.
#[derive(Debug, Serialize, ToSchema, Clone, PartialEq, Eq)]
pub struct GoalMonth {
    /// `YYYY-MM`.
    pub month: String,
    /// Saved balance at the start of the month — what "needed" was worked out from.
    pub opening_balance_minor: i64,
    /// Household cash in minus cash out over the month (so far, for the current one).
    pub left_over_minor: i64,
    /// What had to be left over this month to stay on course for the target.
    pub needed_minor: i64,
    /// False for the current month, which is still filling in.
    pub complete: bool,
}

/// `GET /api/goals/{id}/progress`.
#[derive(Debug, Serialize, ToSchema, Clone, PartialEq, Eq)]
pub struct GoalProgress {
    pub goal: Goal,
    /// Currency every figure here is in (the base currency).
    pub currency: String,
    /// The date the figures describe (today).
    pub as_of: String,
    /// Saved balance across the goal's accounts today.
    pub saved_minor: i64,
    /// Calendar days of the current month elapsed, including today.
    pub days_elapsed: u32,
    pub days_in_month: u32,
    /// Oldest first; the last entry is the current month.
    pub months: Vec<GoalMonth>,
    /// Mean left over across the last [`PACE_MONTHS`] complete months (fewer if the ledger is
    /// younger), or `None` when there are none.
    pub average_left_over_minor: Option<i64>,
    /// The month (`YYYY-MM`) the goal is reached if that average continues, or `None` if it
    /// never is (or there is no average yet).
    pub projected_month: Option<String>,
    /// Currencies with no exchange rate, whose accounts or transactions are left out of every
    /// figure above rather than counted at parity.
    pub unconverted: Vec<String>,
}

/// How many complete months the pace (and so the projection) averages over.
pub const PACE_MONTHS: usize = 6;

/// The monthly growth factor minus one for an annual return in basis points — compounding
/// monthly to exactly the annual rate, rather than the bank-style `annual / 12`.
pub fn monthly_rate(return_bps: i64) -> f64 {
    // Basis points are bounded to 0..=2500 by `SaveGoal::validate`, so the `as` is exact.
    #[allow(clippy::cast_precision_loss)]
    let annual = return_bps as f64 / 10_000.0;
    (1.0 + annual).powf(1.0 / 12.0) - 1.0
}

/// Whole months from the start of `from`'s month to the start of `to`'s — how many monthly
/// contributions fit before a goal due in `to`'s month. Negative once the target has passed.
pub fn months_between(from: NaiveDate, to: NaiveDate) -> i64 {
    (i64::from(to.year()) - i64::from(from.year())) * 12 + i64::from(to.month())
        - i64::from(from.month())
}

/// What has to be added each month, starting from `balance_minor`, for `months_left` months, to
/// reach `target_minor` when the balance grows at `return_bps` a year.
///
/// The balance grows over a month and that month's contribution lands at its end — the
/// ordinary annuity: `target = balance·g + pmt·(g − 1)/i` with `g = (1 + i)^n`. Zero when the
/// balance (with growth) already gets there on its own. With no months left — the target month
/// has arrived or passed — the whole remaining gap is due now.
pub fn needed_per_month(
    balance_minor: i64,
    target_minor: i64,
    months_left: i64,
    return_bps: i64,
) -> i64 {
    #[allow(clippy::cast_precision_loss)]
    let (balance, target) = (balance_minor as f64, target_minor as f64);
    if months_left <= 0 {
        return (target_minor - balance_minor).max(0);
    }
    let i = monthly_rate(return_bps);
    #[allow(clippy::cast_possible_truncation)]
    let n = months_left.min(i64::from(MAX_PROJECTION_MONTHS)) as i32;
    let pmt = if i == 0.0 {
        #[allow(clippy::cast_precision_loss)]
        let n = f64::from(n);
        (target - balance) / n
    } else {
        let g = (1.0 + i).powi(n);
        (target - balance * g) * i / (g - 1.0)
    };
    // Rounded up: a figure that, followed exactly, falls a cent short is not "what it takes".
    #[allow(clippy::cast_possible_truncation)]
    let pmt = pmt.ceil() as i64;
    pmt.max(0)
}

/// How many months of `per_month_minor` it takes, starting from `balance_minor`, to reach
/// `target_minor` at `return_bps` a year — `Some(0)` if it is already reached, `None` if it is
/// not reached within [`MAX_PROJECTION_MONTHS`].
pub fn months_to_reach(
    balance_minor: i64,
    target_minor: i64,
    per_month_minor: i64,
    return_bps: i64,
) -> Option<u32> {
    let i = monthly_rate(return_bps);
    #[allow(clippy::cast_precision_loss)]
    let (mut balance, target, pmt) = (
        balance_minor as f64,
        target_minor as f64,
        per_month_minor as f64,
    );
    (0..=MAX_PROJECTION_MONTHS).find(|_| {
        let reached = balance >= target;
        balance = balance * (1.0 + i) + pmt;
        reached
    })
}

/// The first day of the month `n` months after `date`'s.
pub fn add_months(date: NaiveDate, n: u32) -> NaiveDate {
    let first = date.with_day(1).unwrap_or(date);
    first
        .checked_add_months(chrono::Months::new(n))
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// Follow a plan month by month, the way `needed_per_month` models it.
    fn follow(balance: i64, pmt: i64, months: i64, bps: i64) -> f64 {
        let i = monthly_rate(bps);
        #[allow(clippy::cast_precision_loss)]
        let mut b = balance as f64;
        for _ in 0..months {
            #[allow(clippy::cast_precision_loss)]
            {
                b = b * (1.0 + i) + pmt as f64;
            }
        }
        b
    }

    #[test]
    fn a_months_contributions_count_up_to_the_target_month() {
        // December 2026 to a March 2037 target: December..February inclusive, every year.
        assert_eq!(months_between(d("2026-12-27"), d("2037-03-01")), 123);
        assert_eq!(months_between(d("2026-12-01"), d("2026-12-31")), 0);
        assert_eq!(months_between(d("2027-04-01"), d("2027-03-01")), -1);
    }

    #[test]
    fn monthly_compounding_reaches_exactly_the_annual_rate() {
        let g = (1.0 + monthly_rate(500)).powi(12);
        assert!((g - 1.05).abs() < 1e-12, "got {g}");
        assert_eq!(monthly_rate(0), 0.0);
    }

    #[test]
    fn without_growth_the_gap_is_split_evenly_and_rounded_up() {
        assert_eq!(needed_per_month(0, 1_200_00, 12, 0), 100_00);
        // $100 over three months is $33.34, not $33.33 — the plan has to get there.
        assert_eq!(needed_per_month(0, 100_00, 3, 0), 33_34);
    }

    #[test]
    fn with_growth_following_the_figure_lands_on_the_target() {
        let (balance, target, n, bps) = (612_400_00, 2_000_000_00, 123, 500);
        let pmt = needed_per_month(balance, target, n, bps);
        let end = follow(balance, pmt, n, bps);
        // At or just past the target — never short, and not by more than a month's rounding.
        #[allow(clippy::cast_precision_loss)]
        let target_f = target as f64;
        assert!(end >= target_f && end - target_f < 200.0, "ends at {end}");
        // Growth does real work: without it the same goal costs far more.
        assert!(needed_per_month(balance, target, n, 0) > pmt + 400_000);
    }

    #[test]
    fn a_balance_that_grows_there_alone_needs_nothing() {
        assert_eq!(needed_per_month(1_900_000_00, 2_000_000_00, 120, 500), 0);
        assert_eq!(needed_per_month(2_100_000_00, 2_000_000_00, 12, 0), 0);
    }

    #[test]
    fn once_the_target_month_arrives_the_whole_gap_is_due() {
        assert_eq!(needed_per_month(900_00, 1_000_00, 0, 500), 100_00);
        assert_eq!(needed_per_month(900_00, 1_000_00, -4, 500), 100_00);
        assert_eq!(needed_per_month(1_100_00, 1_000_00, -4, 500), 0);
    }

    #[test]
    fn months_to_reach_agrees_with_needed_per_month() {
        let (balance, target, n, bps) = (612_400_00, 2_000_000_00, 123, 500);
        let pmt = needed_per_month(balance, target, n, bps);
        assert_eq!(months_to_reach(balance, target, pmt, bps), Some(123));
        // A hundred dollars a month less and it takes longer.
        assert!(months_to_reach(balance, target, pmt - 100_00, bps) > Some(123));
    }

    #[test]
    fn months_to_reach_says_never_rather_than_looping() {
        assert_eq!(months_to_reach(0, 1_000_00, 0, 0), None);
        assert_eq!(months_to_reach(0, 1_000_00, -50_00, 500), None);
        assert_eq!(months_to_reach(1_000_00, 1_000_00, 0, 0), Some(0));
    }

    #[test]
    fn add_months_lands_on_the_first() {
        assert_eq!(add_months(d("2026-12-27"), 0), d("2026-12-01"));
        assert_eq!(add_months(d("2026-12-27"), 123), d("2037-03-01"));
    }

    fn save(name: &str, target: i64, bps: i64, accounts: Vec<i64>) -> SaveGoal {
        SaveGoal {
            name: name.to_string(),
            target_minor: Money::new(target).unwrap(),
            target_date: IsoDate::parse("2037-03-01").unwrap(),
            return_bps: bps,
            account_ids: accounts,
            sort_order: 0,
        }
    }

    #[test]
    fn validation_names_every_problem_at_once() {
        assert!(save("Savings", 1_000_00, 500, vec![1]).validate().is_ok());
        let AppError::Validation(msg) = save("  ", 0, 9_000, vec![]).validate().unwrap_err() else {
            panic!("expected a validation error");
        };
        for part in ["name", "target_minor", "return_bps", "account"] {
            assert!(msg.contains(part), "{part} missing from {msg}");
        }
    }
}
