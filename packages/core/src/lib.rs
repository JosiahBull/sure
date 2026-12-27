//! Shared domain types and the workspace error type. No web framework, no database
//! connection management — just the vocabulary every other crate speaks.

// Money is held in minor units and written with a `dollars_cents` digit grouping
// (e.g. `1_000_000_000_000_00` == $1,000,000,000,000.00 — see `money::MAX_MONEY_MINOR`);
// clippy's grouping lint fights that convention, which `sure-api` and `sure-dal` already
// allow crate-wide for the same reason.
#![allow(clippy::inconsistent_digit_grouping)]

pub mod brokerage;
pub mod categories;
pub mod crons;
pub mod currencies;
pub mod equity;
pub mod error;
pub mod external_data;
pub mod goals;
pub mod import;
pub mod iso_date;
pub mod merchants;
pub mod money;
pub mod people;
pub mod providers;
pub mod rules;
pub mod settings;
pub mod stock_prices;
pub mod transactions;
pub mod types;
pub mod valuations;

pub use brokerage::{
    BrokerageActivity30d, BrokerageSnapshot, Dividend, DividendDetail, DividendWithholding,
    HoldingLot, LotKind, Position, SaveHoldingLot, WalletBalance,
};
pub use categories::{Category, CategoryKind, CategoryNode, MAX_CATEGORY_DEPTH, SaveCategory};
pub use crons::{Cron, CronKind, CronRun, CronRunResult, SaveCron};
pub use currencies::{Currency, NewCurrency};
pub use equity::{
    AccountEquity, EquityEvent, EquityEventKind, EquityExercise, EquityGrant, EquityMark,
    RebuildResult, SaveExercise, SaveGrant, SaveMark, VestingStatus,
};
pub use error::{AppError, AppResult, ErrorBody, ErrorDetail};
pub use external_data::ExternalData;
pub use goals::{Goal, GoalMonth, GoalProgress, SaveGoal};
pub use import::{
    BlockingFeed, CutoverRule, ImportBlock, ImportBlockReason, ImportExtra, ImportExtraKind,
    ImportItem, ImportMatch, ImportRecord, ImportResult, ImportSource, ImportUndoResult,
    MAX_UPLOAD_BYTES, Reconciliation,
};
pub use iso_date::IsoDate;
pub use merchants::{Merchant, SaveMerchant};
pub use money::{MAX_MONEY_MINOR, Money};
pub use people::{
    Ownership, Person, SavePerson, SetOwnership, SetOwnershipBulk, effective_ownership,
};
pub use providers::{
    LinkGroupMember, LinkProviderAccount, LinkProviderGroup, Provider, ProviderAccount,
    ProviderKind, ProviderSync, SaveProvider, SyncOutcome, SyncReport, SyncRequest,
};
pub use rules::{
    PreviewMatch, PreviewRequest, Rule, RuleApplicationDetail, RulePreview, RuleRun, RuleRunKind,
    RunResult, SaveRule,
};
pub use settings::{McpMode, Settings, UpdateSettings};
pub use stock_prices::StockPrice;
pub use transactions::{
    BulkDelete, BulkResult, BulkUpdate, CursorKey, DayTotal, FEED_DEFAULT_LIMIT, FEED_MAX_LIMIT,
    Flow, LinkRequest, SaveTransaction, SortDir, Transaction, TransferRequest, TxCursor,
    TxFeedQuery, TxPage, TxQuery, TxSort, TxSummary,
};
pub use types::{
    Account, AccountClass, AccountKind, AccountMetadata, AreaUnit, BrokerageMeta, CryptoMeta,
    DepositoryMeta, GenericMeta, GroupBy, HousePricerLink, Interval, LoanMeta, MileageUnit,
    MortgageMeta, PropertyMeta, RateType, RepaymentFrequency, SaveAccount, SetExcludedFromNetWorth,
    SetSecuredBy, SharesMeta, StudentLoanMeta, TaxTreatment, ValidationMode, VehicleMeta,
};
pub use valuations::{NewValuation, Valuation, ValuationQuery, ValuationSource};
