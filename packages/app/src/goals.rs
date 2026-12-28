//! Savings goals: CRUD, and how each is tracking month by month.
//!
//! The arithmetic lives in `sure_core::goals`; this module gathers its two inputs from the
//! report service — the goal accounts' balance at every month boundary (the net-worth
//! valuation, restricted to those accounts) and the household's cash left over each month
//! (the money-flow graph's monthly totals) — so a goal can never disagree with the Dashboard
//! about either figure.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use sure_core::goals::{
    PACE_MONTHS, add_months, months_between, months_to_reach, needed_per_month,
};
use sure_core::{AppResult, Goal, GoalMonth, GoalProgress, Interval, SaveGoal};

use crate::ports::{Clock, GoalRepo};
use crate::reports::{
    NetWorthInputs, NetWorthQuery, ReportQuery, ReportService, SankeyInputs, last_day_of_month,
};

/// Most months of history a progress request may ask for: ten years.
pub const MAX_HISTORY_MONTHS: u32 = 120;

/// Months of history shown when the request does not say.
pub const DEFAULT_HISTORY_MONTHS: u32 = 12;

pub struct GoalService {
    repo: Arc<dyn GoalRepo>,
    reports: Arc<ReportService>,
    clock: Arc<dyn Clock>,
}

/// Everything [`GoalService::progress_from`] needs, loaded and owned — the same load/compute
/// split as the reports it is built from (see `crate::reports::NetWorthInputs`), so the handler
/// can run the arithmetic on the blocking pool.
pub struct GoalProgressInputs {
    goal: Goal,
    today: NaiveDate,
    /// First day of the oldest month shown.
    first_month: NaiveDate,
    target: NaiveDate,
    balances: NetWorthInputs,
    flow: SankeyInputs,
}

impl GoalService {
    pub fn new(
        repo: Arc<dyn GoalRepo>,
        reports: Arc<ReportService>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            repo,
            reports,
            clock,
        }
    }

    pub async fn list(&self) -> AppResult<Vec<Goal>> {
        self.repo.list().await
    }

    pub async fn get(&self, id: i64) -> AppResult<Goal> {
        self.repo.get(id).await
    }

    pub async fn create(&self, input: SaveGoal) -> AppResult<Goal> {
        self.repo.create(input).await
    }

    pub async fn update(&self, id: i64, input: SaveGoal) -> AppResult<Goal> {
        self.repo.update(id, input).await
    }

    pub async fn delete(&self, id: i64) -> AppResult<()> {
        self.repo.delete(id).await
    }

    /// How a goal is tracking: [`Self::progress_inputs`] then [`Self::progress_from`], for
    /// callers that are not request handlers.
    pub async fn progress(&self, id: i64, months: u32) -> AppResult<GoalProgress> {
        let inputs = self.progress_inputs(id, months).await?;
        Ok(Self::progress_from(inputs))
    }

    /// The awaiting half: the goal, and both report loads over `months` complete months plus
    /// the current one. `months` is clamped to `1..=MAX_HISTORY_MONTHS`.
    pub async fn progress_inputs(&self, id: i64, months: u32) -> AppResult<GoalProgressInputs> {
        let goal = self.repo.get(id).await?;
        self.inputs_for(goal, months).await
    }

    /// [`Self::progress_inputs`] for a goal that has not been saved — what the goal editor
    /// shows while its fields are being chosen. Validated exactly as a save would be, and
    /// reported with id `0`.
    pub async fn preview_inputs(
        &self,
        input: SaveGoal,
        months: u32,
    ) -> AppResult<GoalProgressInputs> {
        input.validate()?;
        let mut account_ids = input.account_ids;
        account_ids.sort_unstable();
        account_ids.dedup();
        let goal = Goal {
            id: 0,
            name: input.name.trim().to_string(),
            target_minor: i64::from(input.target_minor),
            target_date: input.target_date.to_string(),
            return_bps: input.return_bps,
            account_ids,
            sort_order: input.sort_order,
            created_at: String::new(),
            updated_at: String::new(),
        };
        self.inputs_for(goal, months).await
    }

    async fn inputs_for(&self, goal: Goal, months: u32) -> AppResult<GoalProgressInputs> {
        let target = NaiveDate::parse_from_str(&goal.target_date, "%Y-%m-%d").map_err(|_| {
            sure_core::AppError::Internal(anyhow::anyhow!(
                "goal {} has an unreadable target_date {:?}",
                goal.id,
                goal.target_date
            ))
        })?;
        let today = self.clock.today();
        let this_month = add_months(today, 0);
        let months = months.clamp(1, MAX_HISTORY_MONTHS);
        let first_month = this_month
            .checked_sub_months(chrono::Months::new(months))
            .unwrap_or(this_month);
        // The day before the first month: its month-end sample is that month's opening balance.
        let opening = first_month.pred_opt().unwrap_or(first_month);

        let balances = self
            .reports
            .net_worth_inputs(&NetWorthQuery {
                from: Some(opening.to_string()),
                to: Some(today.to_string()),
                interval: Some(Interval::Month),
                accounts: Some(goal.account_ids.clone()),
                ..Default::default()
            })
            .await?;
        let flow = self
            .reports
            .sankey_inputs(&ReportQuery {
                from: Some(first_month.to_string()),
                to: Some(today.to_string()),
                ..Default::default()
            })
            .await?;

        Ok(GoalProgressInputs {
            goal,
            today,
            first_month,
            target,
            balances,
            flow,
        })
    }

    /// The synchronous half: value the accounts at each month boundary, take each month's cash
    /// left over, and work out what each month needed.
    pub fn progress_from(inputs: GoalProgressInputs) -> GoalProgress {
        let GoalProgressInputs {
            goal,
            today,
            first_month,
            target,
            balances,
            flow,
        } = inputs;

        let series = ReportService::net_worth_from(balances);
        let graph = ReportService::sankey_from(flow);

        let balance_on: HashMap<&str, i64> = series
            .points
            .iter()
            .map(|p| (p.as_of.as_str(), p.net_worth_minor))
            .collect();
        let left_over_in: HashMap<&str, i64> = graph
            .months
            .iter()
            .map(|m| (m.month.as_str(), m.inflow_minor - m.outflow_minor))
            .collect();
        let saved_minor = series.points.last().map_or(0, |p| p.net_worth_minor);

        let this_month = add_months(today, 0);
        let mut months = Vec::new();
        let mut month = first_month;
        while month <= this_month {
            let opening = month.pred_opt().unwrap_or(month).to_string();
            let opening_balance_minor = balance_on.get(opening.as_str()).copied().unwrap_or(0);
            let key = month.format("%Y-%m").to_string();
            months.push(GoalMonth {
                left_over_minor: left_over_in.get(key.as_str()).copied().unwrap_or(0),
                needed_minor: needed_per_month(
                    opening_balance_minor,
                    goal.target_minor,
                    months_between(month, target),
                    goal.return_bps,
                ),
                opening_balance_minor,
                month: key,
                complete: month < this_month,
            });
            month = add_months(month, 1);
        }

        let pace: Vec<i64> = months
            .iter()
            .filter(|m| m.complete)
            .rev()
            .take(PACE_MONTHS)
            .map(|m| m.left_over_minor)
            .collect();
        let average_left_over_minor = (!pace.is_empty()).then(|| {
            // Bounded by the money ceiling times 120 months, well inside f64's exact range.
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
            let mean = (pace.iter().sum::<i64>() as f64 / pace.len() as f64).round() as i64;
            mean
        });
        // From the balance this month opened with, as `needed_minor` is: starting from today's
        // balance would count the part of this month already saved, then this month again.
        let opening_this_month = months
            .last()
            .map_or(saved_minor, |m| m.opening_balance_minor);
        let projected_month = average_left_over_minor
            .and_then(|avg| {
                months_to_reach(opening_this_month, goal.target_minor, avg, goal.return_bps)
            })
            .map(|n| add_months(this_month, n).format("%Y-%m").to_string());

        let unconverted: BTreeSet<String> = series
            .unconverted
            .into_iter()
            .chain(graph.unconverted)
            .collect();

        GoalProgress {
            currency: series.currency,
            as_of: today.to_string(),
            saved_minor,
            days_elapsed: today.day(),
            days_in_month: last_day_of_month(today.year(), today.month()).day(),
            months,
            average_left_over_minor,
            projected_month,
            unconverted: unconverted.into_iter().collect(),
            goal,
        }
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use sure_core::{AccountKind, AppError, CategoryKind, Ownership};

    use super::*;
    use crate::ports::{
        AccountCurrency, ActiveAccount, AssetAccount, CurrencyDecimals, ExchangeRateRow,
        FxRatesRepo, LedgerTx, LedgerValuation, ReportCategory, ReportRepo,
        SecuredLiabilityAccount, SpendTransaction,
    };

    const SAVINGS: i64 = 1;
    const EVERYDAY: i64 = 2;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    /// A savings account the goal counts, an everyday account it doesn't, and three months of
    /// salary and spending through the everyday account.
    struct Ledger;

    #[async_trait]
    impl ReportRepo for Ledger {
        async fn base_currency(&self) -> AppResult<String> {
            Ok("NZD".to_string())
        }
        async fn account_currencies(&self) -> AppResult<Vec<AccountCurrency>> {
            Ok([SAVINGS, EVERYDAY]
                .into_iter()
                .map(|id| AccountCurrency {
                    id,
                    currency_code: "NZD".to_string(),
                    ownership: Ownership::Joint,
                    excluded_from_net_worth: false,
                })
                .collect())
        }
        async fn transactions(&self, _from: Option<NaiveDate>) -> AppResult<Vec<LedgerTx>> {
            let tx = |account_id, posted_at: &str, amount_minor| LedgerTx {
                account_id,
                posted_at: posted_at.to_string(),
                amount_minor,
                currency_code: "NZD".to_string(),
            };
            Ok(vec![
                tx(SAVINGS, "2026-01-01", 10_000_00),
                tx(EVERYDAY, "2026-01-01", 5_000_00),
                tx(SAVINGS, "2026-05-15", 1_000_00),
                tx(SAVINGS, "2026-06-15", 2_000_00),
                tx(SAVINGS, "2026-07-15", 500_00),
                tx(SAVINGS, "2026-08-02", 800_00),
            ])
        }
        async fn valuations(&self, _from: Option<NaiveDate>) -> AppResult<Vec<LedgerValuation>> {
            Ok(Vec::new())
        }
        async fn categories(&self) -> AppResult<Vec<ReportCategory>> {
            let cat = |id, name: &str, kind| ReportCategory {
                id,
                parent_id: None,
                name: name.to_string(),
                color: None,
                kind,
            };
            Ok(vec![
                cat(10, "Salary", CategoryKind::Income),
                cat(20, "Groceries", CategoryKind::Expense),
            ])
        }
        async fn spend_transactions(
            &self,
            from: NaiveDate,
            to: NaiveDate,
        ) -> AppResult<Vec<SpendTransaction>> {
            let row = |posted_at: &str, amount_minor, category_id| SpendTransaction {
                id: 0,
                posted_at: posted_at.to_string(),
                amount_minor,
                currency_code: "NZD".to_string(),
                category_id: Some(category_id),
                exclude_from_cashflow: false,
                linked_transaction_id: None,
                account_id: EVERYDAY,
                account_name: "Everyday".to_string(),
                account_kind: AccountKind::Bank,
                counterparty_account_id: None,
                counterparty_account_kind: None,
                counterparty_account_name: None,
                merchant_id: None,
                merchant: None,
                attribution: Ownership::Joint,
            };
            Ok([
                row("2026-04-20", 9_000_00, 10), // before the window
                row("2026-05-01", 3_000_00, 10),
                row("2026-05-09", -1_000_00, 20),
                row("2026-06-01", 3_000_00, 10),
                row("2026-06-09", -2_500_00, 20),
                row("2026-07-01", 3_000_00, 10),
                row("2026-07-09", -1_200_00, 20),
                row("2026-08-02", -100_00, 20),
            ]
            .into_iter()
            .filter(|t| (from..=to).contains(&d(&t.posted_at)))
            .collect())
        }
        async fn earliest_transaction_date(&self) -> AppResult<Option<String>> {
            Ok(Some("2026-01-01".to_string()))
        }
        async fn earliest_valuation_date(&self) -> AppResult<Option<String>> {
            Ok(None)
        }
        async fn active_accounts(&self) -> AppResult<Vec<ActiveAccount>> {
            unreachable!("goals never ask for the balance sheet")
        }
        async fn account(&self, _id: i64) -> AppResult<AssetAccount> {
            unreachable!("goals never ask for an equity position")
        }
        async fn secured_liabilities(
            &self,
            _asset_id: i64,
        ) -> AppResult<Vec<SecuredLiabilityAccount>> {
            unreachable!("goals never ask for an equity position")
        }
    }

    struct NzdOnly;
    #[async_trait]
    impl FxRatesRepo for NzdOnly {
        async fn currency_decimals(&self) -> AppResult<Vec<CurrencyDecimals>> {
            Ok(vec![CurrencyDecimals {
                code: "NZD".to_string(),
                decimal_places: 2,
            }])
        }
        async fn exchange_rates(&self) -> AppResult<Vec<ExchangeRateRow>> {
            Ok(Vec::new())
        }
    }

    struct OneGoal(Goal);
    #[async_trait]
    impl GoalRepo for OneGoal {
        async fn list(&self) -> AppResult<Vec<Goal>> {
            Ok(vec![self.0.clone()])
        }
        async fn get(&self, id: i64) -> AppResult<Goal> {
            if id == self.0.id {
                Ok(self.0.clone())
            } else {
                Err(AppError::NotFound("goal"))
            }
        }
        async fn create(&self, _input: SaveGoal) -> AppResult<Goal> {
            unreachable!()
        }
        async fn update(&self, _id: i64, _input: SaveGoal) -> AppResult<Goal> {
            unreachable!()
        }
        async fn delete(&self, _id: i64) -> AppResult<()> {
            unreachable!()
        }
    }

    fn service(return_bps: i64) -> GoalService {
        let clock = Arc::new(crate::test_clock::FixedClock(d("2026-08-04")));
        let reports = Arc::new(ReportService::new(
            Arc::new(Ledger),
            Arc::new(NzdOnly),
            clock.clone(),
        ));
        let goal = Goal {
            id: 7,
            name: "House deposit".to_string(),
            target_minor: 20_000_00,
            target_date: "2026-12-01".to_string(),
            return_bps,
            account_ids: vec![SAVINGS],
            sort_order: 0,
            created_at: String::new(),
            updated_at: String::new(),
        };
        GoalService::new(Arc::new(OneGoal(goal)), reports, clock)
    }

    #[tokio::test]
    async fn each_month_is_judged_from_the_balance_it_opened_with() {
        let p = service(0).progress(7, 3).await.unwrap();

        // Only the savings account counts; the everyday account's $5,000 is not saved.
        assert_eq!(p.saved_minor, 14_300_00);
        assert_eq!((p.days_elapsed, p.days_in_month), (4, 31));

        let rows: Vec<_> = p
            .months
            .iter()
            .map(|m| {
                (
                    m.month.as_str(),
                    m.opening_balance_minor,
                    m.left_over_minor,
                    m.needed_minor,
                    m.complete,
                )
            })
            .collect();
        assert_eq!(
            rows,
            vec![
                // $10,000 to find in seven months, rounded up to the cent.
                ("2026-05", 10_000_00, 2_000_00, 1_428_58, true),
                ("2026-06", 11_000_00, 500_00, 1_500_00, true),
                ("2026-07", 13_000_00, 1_800_00, 1_400_00, true),
                // Still filling in: four months left from August.
                ("2026-08", 13_500_00, -100_00, 1_625_00, false),
            ]
        );
    }

    #[tokio::test]
    async fn the_pace_is_the_complete_months_only() {
        let p = service(0).progress(7, 3).await.unwrap();
        // ($2,000 + $500 + $1,800) / 3, leaving out August's partial month.
        assert_eq!(p.average_left_over_minor, Some(1_433_33));
        // $6,500 still to find from August's opening $13,500, at $1,433.33 a month, is five
        // months from the start of August. Today's $14,300 would make it four, counting August's
        // first $800 twice: once in the balance and again as a month of saving.
        assert_eq!(p.projected_month.as_deref(), Some("2027-01"));
    }

    #[tokio::test]
    async fn growth_lowers_what_each_month_needs() {
        let flat = service(0).progress(7, 3).await.unwrap();
        let grown = service(500).progress(7, 3).await.unwrap();
        for (a, b) in flat.months.iter().zip(&grown.months) {
            assert!(
                b.needed_minor < a.needed_minor,
                "{} {} {}",
                a.month,
                a.needed_minor,
                b.needed_minor
            );
        }
    }

    #[tokio::test]
    async fn a_preview_reads_exactly_like_the_saved_goal() {
        let svc = service(0);
        let saved = svc.progress(7, 3).await.unwrap();
        let draft = SaveGoal {
            name: "House deposit".to_string(),
            target_minor: sure_core::Money::new(20_000_00).unwrap(),
            target_date: sure_core::IsoDate::parse("2026-12-01").unwrap(),
            return_bps: 0,
            account_ids: vec![SAVINGS, SAVINGS],
            sort_order: 0,
        };
        let preview = svc.preview_inputs(draft.clone(), 3).await.unwrap();
        let preview = GoalService::progress_from(preview);
        assert_eq!(preview.goal.id, 0);
        assert_eq!(preview.goal.account_ids, vec![SAVINGS]);
        assert_eq!(
            (
                preview.saved_minor,
                &preview.months,
                preview.projected_month
            ),
            (saved.saved_minor, &saved.months, saved.projected_month)
        );

        let invalid = SaveGoal {
            account_ids: vec![],
            ..draft
        };
        assert!(matches!(
            svc.preview_inputs(invalid, 3).await,
            Err(AppError::Validation(_))
        ));
    }

    #[tokio::test]
    async fn an_unknown_goal_is_not_found() {
        assert!(matches!(
            service(0).progress(8, 3).await,
            Err(AppError::NotFound(_))
        ));
    }
}
