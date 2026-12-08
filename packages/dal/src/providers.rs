use std::collections::HashMap;

use serde_json::json;
use sure_core::{AppError, AppResult, ExternalData, SyncOutcome};
pub use sure_core::{
    LinkGroupMember, LinkProviderAccount, LinkProviderGroup, Provider, ProviderSync, SaveProvider,
    SyncRequest,
};

use crate::Db;

#[tracing::instrument(level = "debug", skip_all)]
async fn resolve_merchant(
    db: &Db,
    cache: &mut HashMap<String, (i64, Option<i64>)>,
    name: &str,
    default_category_id: Option<i64>,
) -> AppResult<(i64, Option<i64>)> {
    let key = name.to_lowercase();
    if let Some(&id) = cache.get(&key) {
        return Ok(id);
    }
    let merchant = crate::merchants::find_or_create(db, name, default_category_id).await?;
    let resolved = (merchant.id, merchant.category_id);
    cache.insert(key, resolved);
    Ok(resolved)
}

#[derive(Debug)]
pub struct ProviderRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub account_id: i64,
    pub config: String,
    pub enabled: bool,
    pub last_synced_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<ProviderRow> for Provider {
    fn from(r: ProviderRow) -> Self {
        Provider {
            config: serde_json::from_str(&r.config).unwrap_or_else(|_| json!({})),
            id: r.id,
            name: r.name,
            kind: r.kind,
            account_id: r.account_id,
            enabled: r.enabled,
            last_synced_at: r.last_synced_at,
            // Filled in by the read paths (`list`, `get`, `update`), which join the history on.
            // `None` here is the honest answer for the *write* paths this conversion also
            // serves: `create`/`link`/`link_group` return a connection that has, by
            // construction, never been synced.
            last_sync: None,
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

/// A normalised transaction handed from a provider to be imported (dedupe on external id).
#[derive(Debug, Clone)]
pub struct ImportRow {
    pub external_id: String,
    pub posted_at: String,
    pub amount_minor: i64,
    pub currency_code: Option<String>,
    pub description: String,
    pub merchant: Option<String>,
    /// What the source said about the transaction, stored as JSON for rules to match on.
    /// The import never turns it into a category itself.
    pub external_data: Option<ExternalData>,
    /// Excluded from spend/income reports, but still counted towards balances and net
    /// worth. What an opening-balance row needs: it moves the account's value without
    /// being money earned or spent.
    pub exclude_from_cashflow: bool,
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn list(db: &Db) -> AppResult<Vec<Provider>> {
    let rows = sqlx::query_as!(
        ProviderRow,
        r#"SELECT id AS "id!", name, kind, account_id, config, enabled AS "enabled!: bool",
                  last_synced_at, created_at, updated_at
             FROM providers ORDER BY id"#
    )
    .fetch_all(db)
    .await?;
    let mut newest = latest_syncs(db).await?;
    Ok(rows
        .into_iter()
        .map(|r| Provider {
            last_sync: newest.remove(&r.id),
            ..Provider::from(r)
        })
        .collect())
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn get(db: &Db, id: i64) -> AppResult<Provider> {
    let row = sqlx::query_as!(
        ProviderRow,
        r#"SELECT id AS "id!", name, kind, account_id, config, enabled AS "enabled!: bool",
                  last_synced_at, created_at, updated_at
             FROM providers WHERE id=?1"#,
        id
    )
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound("provider"))?;
    Ok(Provider {
        last_sync: latest_sync(db, id).await?,
        ..Provider::from(row)
    })
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn create(db: &Db, input: SaveProvider) -> AppResult<Provider> {
    let config = input.config.clone().unwrap_or_else(|| json!({}));
    let name = input.name.trim();
    let config = config.to_string();
    let row = sqlx::query_as!(
        ProviderRow,
        r#"INSERT INTO providers (name, kind, account_id, config, enabled)
           VALUES (?1,?2,?3,?4,?5)
           RETURNING id AS "id!", name, kind, account_id, config, enabled AS "enabled!: bool",
                     last_synced_at, created_at, updated_at"#,
        name,
        input.kind,
        input.account_id,
        config,
        input.enabled
    )
    .fetch_one(db)
    .await
    .map_err(map_fk)?;
    Ok(row.into())
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn update(db: &Db, id: i64, input: SaveProvider) -> AppResult<Provider> {
    let config = input.config.clone().unwrap_or_else(|| json!({}));
    let name = input.name.trim();
    let config = config.to_string();
    let row = sqlx::query_as!(
        ProviderRow,
        r#"UPDATE providers SET name=?2, kind=?3, account_id=?4, config=?5, enabled=?6,
              updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
           WHERE id=?1
           RETURNING id AS "id!", name, kind, account_id, config, enabled AS "enabled!: bool",
                     last_synced_at, created_at, updated_at"#,
        id,
        name,
        input.kind,
        input.account_id,
        config,
        input.enabled
    )
    .fetch_optional(db)
    .await
    .map_err(map_fk)?
    .ok_or(AppError::NotFound("provider"))?;
    // Editing a connection does not sync it, so its history is whatever it already was —
    // returning `None` here would tell a client that had just renamed a healthy connection it
    // had never been synced.
    Ok(Provider {
        last_sync: latest_sync(db, id).await?,
        ..Provider::from(row)
    })
}

/// Link an upstream account to a local one, creating the local account first if
/// requested — atomically, so a failed provider insert can't leave an orphaned account.
#[tracing::instrument(level = "debug", skip_all)]
pub async fn link(db: &Db, input: LinkProviderAccount) -> AppResult<Provider> {
    if input.new_account.is_some() == input.existing_account_id.is_some() {
        return Err(AppError::validation(
            "link requires exactly one of 'new_account' or 'existing_account_id'",
        ));
    }

    // The currency-existence check reads the pool directly (mirrors `transactions::unlink`
    // fetching outside the transaction); it's a plain lookup, not a mutation. `Linked` mode
    // asks only for what an upstream feed can actually know — see `ValidationMode`.
    let new_account_metadata = match &input.new_account {
        Some(a) => Some(crate::accounts::validate(db, a, crate::accounts::Write::Linked).await?),
        None => None,
    };

    let mut tx = db.begin().await?;

    let account_id =
        if let (Some(new_account), Some(metadata)) = (&input.new_account, &new_account_metadata) {
            crate::accounts::insert(&mut tx, new_account, metadata)
                .await?
                .id
        } else {
            let id = input
                .existing_account_id
                .expect("validated exactly-one above");
            let exists = sqlx::query_scalar!("SELECT COUNT(*) FROM accounts WHERE id=?1", id)
                .fetch_one(&mut *tx)
                .await?;
            if exists == 0 {
                return Err(AppError::NotFound("account"));
            }
            id
        };

    let config = json!({ "external_account_id": input.external_id }).to_string();
    let name = input.name.trim();
    let row = sqlx::query_as!(
        ProviderRow,
        r#"INSERT INTO providers (name, kind, account_id, config, enabled)
           VALUES (?1,?2,?3,?4,1)
           RETURNING id AS "id!", name, kind, account_id, config, enabled AS "enabled!: bool",
                     last_synced_at, created_at, updated_at"#,
        name,
        input.kind,
        account_id,
        config
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(map_fk)?;

    tx.commit().await?;
    Ok(row.into())
}

/// Link several upstream accounts to one local account in a single transaction — see
/// [`LinkProviderGroup`]. Creates (or resolves) the account once, then inserts one
/// `providers` row per member. Returns the created rows in input order.
#[tracing::instrument(level = "debug", skip_all)]
pub async fn link_group(db: &Db, input: LinkProviderGroup) -> AppResult<Vec<Provider>> {
    if input.new_account.is_some() == input.existing_account_id.is_some() {
        return Err(AppError::validation(
            "link requires exactly one of 'new_account' or 'existing_account_id'",
        ));
    }
    if input.members.is_empty() {
        return Err(AppError::validation(
            "link group requires at least one member",
        ));
    }

    let new_account_metadata = match &input.new_account {
        Some(a) => Some(crate::accounts::validate(db, a, crate::accounts::Write::Linked).await?),
        None => None,
    };

    let mut tx = db.begin().await?;

    let account_id =
        if let (Some(new_account), Some(metadata)) = (&input.new_account, &new_account_metadata) {
            crate::accounts::insert(&mut tx, new_account, metadata)
                .await?
                .id
        } else {
            let id = input
                .existing_account_id
                .expect("validated exactly-one above");
            let exists = sqlx::query_scalar!("SELECT COUNT(*) FROM accounts WHERE id=?1", id)
                .fetch_one(&mut *tx)
                .await?;
            if exists == 0 {
                return Err(AppError::NotFound("account"));
            }
            id
        };

    let mut providers = Vec::with_capacity(input.members.len());
    for member in &input.members {
        let config = json!({ "external_account_id": member.external_id }).to_string();
        let name = member.name.trim();
        let row = sqlx::query_as!(
            ProviderRow,
            r#"INSERT INTO providers (name, kind, account_id, config, enabled)
               VALUES (?1,?2,?3,?4,1)
               RETURNING id AS "id!", name, kind, account_id, config, enabled AS "enabled!: bool",
                         last_synced_at, created_at, updated_at"#,
            name,
            input.kind,
            account_id,
            config
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(map_fk)?;
        providers.push(Provider::from(row));
    }

    tx.commit().await?;
    Ok(providers)
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn delete(db: &Db, id: i64) -> AppResult<()> {
    let res = sqlx::query!("DELETE FROM providers WHERE id=?1", id)
        .execute(db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("provider"));
    }
    Ok(())
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn account_currency(db: &Db, account_id: i64) -> AppResult<String> {
    Ok(
        sqlx::query_scalar!("SELECT currency_code FROM accounts WHERE id=?1", account_id)
            .fetch_one(db)
            .await?,
    )
}

/// Transactions written per SQL statement, and per transaction.
///
/// SQLite's ceiling is 32766 bound variables in one statement
/// (`SQLITE_MAX_VARIABLE_NUMBER`); the insert below binds 11 per row, so 1000 rows uses
/// 11 000 of them and leaves room for a dozen more columns before the limit is anywhere
/// near. The other half of the choice is failure cost: a chunk is one transaction, so a
/// rollback (or a [`crate::with_busy_retry`] replay) loses at most a thousand rows of work,
/// while a 100 000-row import still takes 100 write-lock acquisitions instead of 100 000.
const IMPORT_CHUNK_ROWS: usize = 1000;

/// Per-row values that had to be looked up (or created) before the row could be written:
/// the currency it settles in, the merchant it resolved to and that merchant's default
/// category, and the external data rendered to the JSON the column holds.
struct ResolvedRow {
    currency_code: String,
    merchant_id: Option<i64>,
    category_id: Option<i64>,
    external_data: Option<String>,
}

/// Insert fetched transactions, deduping on (provider, external_id), and find or create
/// merchants from source-supplied enrichment. Returns (imported, skipped).
///
/// The only category an import sets is a known merchant's saved default. Everything else is
/// left to the rules that run after it (`RuleService::categorize_new`), which can read the
/// source's own labels in `external_data`.
///
/// A row that already exists is not rewritten — except that one with no `external_data` yet
/// takes it from the fresh copy, so transactions imported before the column existed fill in
/// whenever their source sends them again.
///
/// Writes in chunked transactions of [`IMPORT_CHUNK_ROWS`]. Row-at-a-time autocommit — what
/// this did before — took the database's write lock once per row, so a 100 000-row backfill
/// was 100 000 lock acquisitions and 100 000 fsync-able commits, each one a chance for a
/// concurrent writer to collide and (past `busy_timeout`) fail the whole import with a 500.
/// Every writer of a transaction row goes through here, including the ASB CSV importer and
/// the brokerage wallet import, so they all get the batching and the retry.
#[tracing::instrument(level = "debug", skip_all)]
pub async fn import_transactions(
    db: &Db,
    account_id: i64,
    account_currency: &str,
    provider_tag: &str,
    rows: &[ImportRow],
) -> AppResult<(i64, i64)> {
    let mut imported = 0i64;
    let mut skipped = 0i64;
    // Caches so a sync of many transactions sharing a handful of merchants/categories
    // (the common case) doesn't re-look-up the same name on every row.
    let mut merchant_cache = HashMap::new();

    for chunk in rows.chunks(IMPORT_CHUNK_ROWS) {
        // Resolve merchants/categories *before* opening the write transaction. Find-or-create
        // is itself a query and sometimes an insert; doing it with the chunk's transaction
        // open would hold the single write lock across every one of those round trips.
        let mut resolved = Vec::with_capacity(chunk.len());
        for t in chunk {
            // A newly-seen merchant gets no default: defaults are a person's choice, and the
            // source's label already reaches the rules through `external_data`.
            let (merchant_id, category_id) = match &t.merchant {
                Some(name) if !name.trim().is_empty() => {
                    let (id, default_category_id) =
                        resolve_merchant(db, &mut merchant_cache, name, None).await?;
                    (Some(id), default_category_id)
                }
                _ => (None, None),
            };
            resolved.push(ResolvedRow {
                currency_code: t
                    .currency_code
                    .clone()
                    .unwrap_or_else(|| account_currency.to_string()),
                merchant_id,
                category_id,
                external_data: t
                    .external_data
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()
                    .map_err(|e| AppError::Internal(e.into()))?,
            });
        }

        // One transaction for the chunk, replayed if another writer held the lock. Safe to
        // replay: a refused transaction committed nothing, and the insert is
        // `OR IGNORE` on (provider, external_id) anyway.
        let inserted = crate::with_busy_retry("providers::import_transactions", || {
            insert_chunk(db, account_id, provider_tag, chunk, &resolved)
        })
        .await?;
        imported += inserted;
        skipped += chunk.len() as i64 - inserted;
    }
    Ok((imported, skipped))
}

/// Write one chunk of already-resolved rows in a single transaction, returning how many were
/// new.
///
/// `INSERT OR IGNORE` makes the dedupe on `(provider, external_id)` the database's job, and
/// `rows_affected` on the multi-row statement counts exactly the rows that were not already
/// there — which is what the caller reports as `imported`, the rest being `skipped`.
async fn insert_chunk(
    db: &Db,
    account_id: i64,
    provider_tag: &str,
    chunk: &[ImportRow],
    resolved: &[ResolvedRow],
) -> AppResult<i64> {
    debug_assert_eq!(chunk.len(), resolved.len());
    let mut tx = db.begin().await?;
    // The one query in this module the compile-time checker cannot see: the number of
    // `VALUES` tuples is the chunk's length, so the SQL text is only known at runtime and
    // `sqlx::query!` needs a literal. The column list and its twelve `push_bind`s below are
    // therefore matched by hand — keep them in step.
    let mut builder = sqlx::QueryBuilder::new(
        "INSERT OR IGNORE INTO transactions
            (account_id, posted_at, amount_minor, currency_code, description, merchant,
             merchant_id, category_id, external_data, provider, external_id, exclude_from_cashflow) ",
    );
    builder.push_values(chunk.iter().zip(resolved), |mut row, (t, r)| {
        row.push_bind(account_id)
            .push_bind(t.posted_at.as_str())
            .push_bind(t.amount_minor)
            .push_bind(r.currency_code.as_str())
            .push_bind(t.description.as_str())
            .push_bind(t.merchant.as_deref())
            .push_bind(r.merchant_id)
            .push_bind(r.category_id)
            .push_bind(r.external_data.as_deref())
            .push_bind(provider_tag)
            .push_bind(t.external_id.as_str())
            .push_bind(t.exclude_from_cashflow);
    });
    let inserted = builder.build().execute(&mut *tx).await?.rows_affected();

    // Fill in `external_data` on rows that were already here without it. Keyed by external id
    // in one JSON object, so the whole chunk is one checked statement whatever its length.
    // Only a NULL is filled: external data is never rewritten once recorded, so a rule that
    // has already run on it saw what the row still says.
    let fill: serde_json::Map<String, serde_json::Value> = chunk
        .iter()
        .zip(resolved)
        .filter_map(|(t, r)| {
            let data = r.external_data.as_deref()?;
            Some((t.external_id.clone(), serde_json::from_str(data).ok()?))
        })
        .collect();
    if !fill.is_empty() {
        let fill = serde_json::Value::Object(fill).to_string();
        sqlx::query!(
            r#"UPDATE transactions
                  SET external_data = j.value,
                      updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
                 FROM json_each(?2) AS j
                WHERE transactions.provider = ?1
                  AND transactions.external_id = j.key
                  AND transactions.external_data IS NULL"#,
            provider_tag,
            fill
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(inserted as i64)
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn update_last_synced(db: &Db, id: i64) -> AppResult<()> {
    sqlx::query!(
        "UPDATE providers SET last_synced_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id=?1",
        id
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Parse a stored `status` TEXT column into the domain enum, exactly like
/// `sure_dal::accounts::AccountRow`'s `TryFrom<AccountRow> for Account` does — every
/// writer goes through `SyncOutcome::as_str`, so an unparseable value means the row
/// came from something else entirely and deserves a real error, not a silent default.
fn parse_status(status: String) -> AppResult<SyncOutcome> {
    status
        .parse()
        .map_err(|e: String| AppError::Internal(anyhow::anyhow!(e)))
}

#[derive(Debug)]
struct ProviderSyncRow {
    id: i64,
    provider_id: i64,
    imported: i64,
    skipped: i64,
    status: String,
    detail: Option<String>,
    created_at: String,
}

impl TryFrom<ProviderSyncRow> for ProviderSync {
    type Error = AppError;

    fn try_from(r: ProviderSyncRow) -> AppResult<Self> {
        Ok(ProviderSync {
            status: parse_status(r.status)?,
            id: r.id,
            provider_id: r.provider_id,
            imported: r.imported,
            skipped: r.skipped,
            detail: r.detail,
            created_at: r.created_at,
        })
    }
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn record_sync(
    db: &Db,
    provider_id: i64,
    imported: i64,
    skipped: i64,
    status: SyncOutcome,
    detail: Option<&str>,
) -> AppResult<ProviderSync> {
    let status = status.as_str();
    sqlx::query_as!(
        ProviderSyncRow,
        r#"INSERT INTO provider_syncs (provider_id, imported, skipped, status, detail)
           VALUES (?1,?2,?3,?4,?5)
           RETURNING id AS "id!", provider_id, imported, skipped, status, detail, created_at"#,
        provider_id,
        imported,
        skipped,
        status,
        detail
    )
    .fetch_one(db)
    .await?
    .try_into()
}

/// The newest sync attempt for every provider that has one, keyed by provider id.
///
/// One query for the whole connection list, rather than one per row: `GET /api/providers` is
/// read on every visit to the Bank sync page, and a per-row lookup would turn a page render
/// into N+1 round trips for a fact the UI needs on every single row.
///
/// `MAX(id)` rather than `MAX(created_at)`. The timestamp is `strftime('%Y-%m-%dT%H:%M:%fZ')`,
/// so two attempts inside the same millisecond — which the initial sync after a group link
/// routinely produces — carry the same value and `MAX` picks one arbitrarily. The id is
/// monotonic and always breaks the tie the right way round.
#[tracing::instrument(level = "debug", skip_all)]
async fn latest_syncs(db: &Db) -> AppResult<HashMap<i64, ProviderSync>> {
    sqlx::query_as!(
        ProviderSyncRow,
        r#"SELECT s.id AS "id!", s.provider_id, s.imported, s.skipped, s.status, s.detail,
                  s.created_at
             FROM provider_syncs s
             JOIN (SELECT provider_id, MAX(id) AS id FROM provider_syncs GROUP BY provider_id) n
               ON n.id = s.id"#
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| {
        let provider_id = r.provider_id;
        ProviderSync::try_from(r).map(|s| (provider_id, s))
    })
    .collect()
}

/// The most recent recorded run of one provider, or `None` if it has never been tried.
///
/// Two callers, wanting the same row for different reasons: the sync cooldown, on every
/// `POST /providers/{id}/sync`, and [`get`]/[`update`], which hang it off the returned
/// `Provider` so a client can tell a connection that works from one that merely exists.
///
/// `LIMIT 1` rather than taking the head of [`list_syncs`], which is the same query without the
/// limit: reading a household's entire sync history to discard all but the newest is work that
/// grows with every poll, forever. [`latest_syncs`] is the same reasoning across the whole list.
#[tracing::instrument(level = "debug", skip_all)]
pub async fn latest_sync(db: &Db, provider_id: i64) -> AppResult<Option<ProviderSync>> {
    sqlx::query_as!(
        ProviderSyncRow,
        r#"SELECT id AS "id!", provider_id, imported, skipped, status, detail, created_at
             FROM provider_syncs WHERE provider_id=?1 ORDER BY id DESC LIMIT 1"#,
        provider_id
    )
    .fetch_optional(db)
    .await?
    .map(ProviderSync::try_from)
    .transpose()
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn list_syncs(db: &Db, provider_id: i64) -> AppResult<Vec<ProviderSync>> {
    sqlx::query_as!(
        ProviderSyncRow,
        r#"SELECT id AS "id!", provider_id, imported, skipped, status, detail, created_at
             FROM provider_syncs WHERE provider_id=?1 ORDER BY id DESC"#,
        provider_id
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(ProviderSync::try_from)
    .collect()
}

// `sqlx::Error` is `#[non_exhaustive]` upstream, so a catch-all is the only option here
// (CLAUDE.md rule 2's escape hatch) — every other arm above is exhaustive over our own
// types.
#[allow(clippy::wildcard_enum_match_arm)]
fn map_fk(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(ref db) if db.is_foreign_key_violation() => {
            AppError::validation("referenced account does not exist")
        }
        other => AppError::from(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;
    use std::str::FromStr;
    use sure_core::AccountKind;
    use sure_core::CategoryKind;

    async fn test_db() -> Db {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::migrate(&pool).await.unwrap();
        pool
    }

    /// An input a *person* could have submitted: complete enough for the account form's
    /// rules, so the same helper works whether a test links it or creates it outright.
    fn new_account_input(name: &str) -> sure_core::SaveAccount {
        sure_core::SaveAccount {
            name: name.to_string(),
            kind: AccountKind::Bank,
            currency_code: "NZD".to_string(),
            institution: Some("ANZ".to_string()),
            metadata: None,
            archived: false,
            sort_order: 0,
            opening_balance_minor: Some(0),
            opening_balance_date: Some("2020-01-01".to_string()),
            // These tests don't care who owns the account; joint needs no person row.
            ownership: sure_core::Ownership::Joint,
        }
    }

    /// What the link path actually receives: a name, a kind and a currency, because that is
    /// all an upstream feed reports — no institution, no metadata, no opening balance.
    fn discovered_account_input(name: &str) -> sure_core::SaveAccount {
        sure_core::SaveAccount {
            name: name.to_string(),
            kind: AccountKind::Bank,
            currency_code: "NZD".to_string(),
            institution: None,
            metadata: None,
            archived: false,
            sort_order: 0,
            opening_balance_minor: None,
            opening_balance_date: None,
            // These tests don't care who owns the account; joint needs no person row.
            ownership: sure_core::Ownership::Joint,
        }
    }

    #[tokio::test]
    async fn links_a_new_account() {
        let db = test_db().await;
        let provider = link(
            &db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: "acc_123".to_string(),
                name: "Everyday".to_string(),
                new_account: Some(new_account_input("Everyday")),
                existing_account_id: None,
            },
        )
        .await
        .unwrap();

        assert_eq!(provider.kind, "akahu");
        assert_eq!(provider.config["external_account_id"], "acc_123");

        let account = crate::accounts::get(&db, provider.account_id)
            .await
            .unwrap();
        assert_eq!(account.name, "Everyday");
    }

    /// The link path runs `ValidationMode::Linked`, which asks only for what a feed can
    /// know. A bank account created by hand needs an institution and an opening balance;
    /// a discovered one supplies neither, and must still link — and still read back.
    #[tokio::test]
    async fn links_an_account_a_feed_could_only_partly_describe() {
        let db = test_db().await;
        let provider = link(
            &db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: "acc_789".to_string(),
                name: "Everyday".to_string(),
                new_account: Some(discovered_account_input("Everyday")),
                existing_account_id: None,
            },
        )
        .await
        .unwrap();

        let account = crate::accounts::get(&db, provider.account_id)
            .await
            .unwrap();
        assert_eq!(account.institution, None);
        assert!(matches!(
            account.metadata,
            sure_core::AccountMetadata::Depository(_)
        ));
    }

    #[tokio::test]
    async fn links_an_existing_account() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Savings"))
            .await
            .unwrap();

        let provider = link(
            &db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: "acc_456".to_string(),
                name: "Savings feed".to_string(),
                new_account: None,
                existing_account_id: Some(account.id),
            },
        )
        .await
        .unwrap();

        assert_eq!(provider.account_id, account.id);
        // No second account was created.
        assert_eq!(list(&db).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn rejects_neither_target_set() {
        let db = test_db().await;
        let result = link(
            &db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: "acc_1".to_string(),
                name: "x".to_string(),
                new_account: None,
                existing_account_id: None,
            },
        )
        .await;
        assert!(matches!(result, Err(AppError::Validation(_))));
    }

    #[tokio::test]
    async fn rejects_both_targets_set() {
        let db = test_db().await;
        let result = link(
            &db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: "acc_1".to_string(),
                name: "x".to_string(),
                new_account: Some(new_account_input("x")),
                existing_account_id: Some(1),
            },
        )
        .await;
        assert!(matches!(result, Err(AppError::Validation(_))));
    }

    #[tokio::test]
    async fn rejects_a_missing_existing_account() {
        let db = test_db().await;
        let result = link(
            &db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: "acc_1".to_string(),
                name: "x".to_string(),
                new_account: None,
                existing_account_id: Some(999),
            },
        )
        .await;
        assert!(matches!(result, Err(AppError::NotFound(_))));
    }

    fn brokerage_account_input(name: &str) -> sure_core::SaveAccount {
        sure_core::SaveAccount {
            name: name.to_string(),
            kind: AccountKind::Brokerage,
            currency_code: "NZD".to_string(),
            institution: Some("Sharesies".to_string()),
            metadata: Some(sure_core::AccountMetadata::Brokerage(
                sure_core::BrokerageMeta {
                    broker: Some("Sharesies".to_string()),
                    ..Default::default()
                },
            )),
            archived: false,
            sort_order: 0,
            // The one kind with no opening balance — its value comes from the holdings ledger.
            opening_balance_minor: None,
            opening_balance_date: None,
            // These tests don't care who owns the account; joint needs no person row.
            ownership: sure_core::Ownership::Joint,
        }
    }

    #[tokio::test]
    async fn link_group_creates_one_account_and_a_provider_per_member() {
        let db = test_db().await;
        let providers = link_group(
            &db,
            LinkProviderGroup {
                kind: "akahu".to_string(),
                members: vec![
                    LinkGroupMember {
                        external_id: "acc_nzd".to_string(),
                        name: "NZD Wallet".to_string(),
                    },
                    LinkGroupMember {
                        external_id: "acc_usd".to_string(),
                        name: "USD Wallet".to_string(),
                    },
                    LinkGroupMember {
                        external_id: "acc_aud".to_string(),
                        name: "AUD Wallet".to_string(),
                    },
                ],
                new_account: Some(brokerage_account_input("Sharesies")),
                existing_account_id: None,
            },
        )
        .await
        .unwrap();

        assert_eq!(providers.len(), 3);
        // All three provider rows point at the same, single new account.
        let account_id = providers[0].account_id;
        assert!(providers.iter().all(|p| p.account_id == account_id));
        let accounts = crate::accounts::list(&db, false).await.unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].kind, AccountKind::Brokerage);
        assert_eq!(
            providers
                .iter()
                .map(|p| p.config["external_account_id"]
                    .as_str()
                    .unwrap()
                    .to_string())
                .collect::<Vec<_>>(),
            vec!["acc_nzd", "acc_usd", "acc_aud"],
        );
    }

    #[tokio::test]
    async fn link_group_attaches_all_members_to_an_existing_account() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, brokerage_account_input("Sharesies"))
            .await
            .unwrap();
        let providers = link_group(
            &db,
            LinkProviderGroup {
                kind: "akahu".to_string(),
                members: vec![
                    LinkGroupMember {
                        external_id: "acc_nzd".to_string(),
                        name: "NZD Wallet".to_string(),
                    },
                    LinkGroupMember {
                        external_id: "acc_usd".to_string(),
                        name: "USD Wallet".to_string(),
                    },
                ],
                new_account: None,
                existing_account_id: Some(account.id),
            },
        )
        .await
        .unwrap();
        assert_eq!(providers.len(), 2);
        assert!(providers.iter().all(|p| p.account_id == account.id));
        assert_eq!(crate::accounts::list(&db, false).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn link_group_rejects_an_empty_member_list() {
        let db = test_db().await;
        let result = link_group(
            &db,
            LinkProviderGroup {
                kind: "akahu".to_string(),
                members: vec![],
                new_account: Some(brokerage_account_input("Sharesies")),
                existing_account_id: None,
            },
        )
        .await;
        assert!(matches!(result, Err(AppError::Validation(_))));
    }

    // ---- the health a connection carries with it ------------------------------------

    /// A connection reports the last thing that happened to it, and reports it from the *list*.
    ///
    /// The `providers` row existing says nothing about whether the feed works, and every client
    /// that renders a connection needs both facts. Reading them per row would be N+1 queries on
    /// a page load; reading them from a second query, as `list` does, is one.
    #[tokio::test]
    async fn a_listed_connection_carries_its_most_recent_sync() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let synced = link_to(&db, account.id, "acc_synced").await;
        let never = link_to(&db, account.id, "acc_never").await.id;

        record_sync(&db, synced.id, 3, 0, SyncOutcome::Ok, None)
            .await
            .unwrap();

        let listed = list(&db).await.unwrap();
        let by_id: HashMap<i64, &Provider> = listed.iter().map(|p| (p.id, p)).collect();
        let last = by_id[&synced.id]
            .last_sync
            .as_ref()
            .expect("a synced connection reports its sync");
        assert_eq!(last.status, SyncOutcome::Ok);
        assert_eq!(last.imported, 3);
        // Not "some sync": the one belonging to *this* connection. A join keyed wrongly would
        // otherwise hand every row the same history.
        assert_eq!(last.provider_id, synced.id);
        assert!(
            by_id[&never].last_sync.is_none(),
            "a connection nothing has synced must not borrow a neighbour's history"
        );

        // …and one connection at a time reads the same way.
        assert_eq!(
            get(&db, synced.id).await.unwrap().last_sync.map(|s| s.id),
            Some(last.id)
        );
        assert!(get(&db, never).await.unwrap().last_sync.is_none());
    }

    /// "Most recent" is decided by id, and it has to be.
    ///
    /// `created_at` is `strftime('%Y-%m-%dT%H:%M:%fZ')` — millisecond resolution — and these
    /// three rows are written well inside one millisecond, which is also what the initial sync
    /// after a group link produces. `MAX(created_at)` would pick among the ties arbitrarily, so
    /// a connection that had just been recorded as disconnected could keep reporting the `ok`
    /// from the attempt before it.
    #[tokio::test]
    async fn the_newest_sync_wins_even_when_the_timestamps_tie() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let provider = link_to(&db, account.id, "acc_1").await;

        for status in [
            SyncOutcome::Ok,
            SyncOutcome::Error,
            SyncOutcome::Disconnected,
        ] {
            record_sync(&db, provider.id, 0, 0, status, Some("detail"))
                .await
                .unwrap();
        }
        // The tie is *forced* rather than hoped for. Three `record_sync` calls usually do land
        // inside one millisecond, but "usually" is a flaky test — and the timestamps are the
        // only thing being staged here, so the ids stay exactly the ones the real writer
        // assigned, in the real order.
        sqlx::query!("UPDATE provider_syncs SET created_at='2026-08-16T00:00:00.000Z'")
            .execute(&db)
            .await
            .unwrap();
        let history = list_syncs(&db, provider.id).await.unwrap();
        assert!(
            history
                .iter()
                .all(|s| s.created_at == history[0].created_at),
            "these rows share a timestamp, so only the id can order them"
        );

        for last in [
            list(&db).await.unwrap()[0].last_sync.clone(),
            get(&db, provider.id).await.unwrap().last_sync,
        ] {
            assert_eq!(
                last.expect("a synced connection").status,
                SyncOutcome::Disconnected
            );
        }
    }

    /// A brand-new connection has no history, and saying so is the honest answer rather than an
    /// omission — nothing has synced it at the moment it is returned. Editing one, by contrast,
    /// must not *lose* the history it already had: a rename would otherwise tell a client that a
    /// healthy connection had never been synced.
    #[tokio::test]
    async fn creating_a_connection_reports_no_history_and_editing_one_keeps_it() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let provider = link_to(&db, account.id, "acc_1").await;
        assert!(provider.last_sync.is_none(), "nothing has synced it yet");

        record_sync(
            &db,
            provider.id,
            0,
            0,
            SyncOutcome::Disconnected,
            Some("gone"),
        )
        .await
        .unwrap();
        let renamed = update(
            &db,
            provider.id,
            SaveProvider {
                name: "Akahu — renamed".to_string(),
                kind: "akahu".to_string(),
                account_id: account.id,
                config: Some(provider.config.clone()),
                enabled: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(renamed.name, "Akahu — renamed");
        assert_eq!(
            renamed.last_sync.map(|s| s.status),
            Some(SyncOutcome::Disconnected),
        );
    }

    /// Link a feed to an existing account, for the tests above that only care that a
    /// `providers` row exists.
    async fn link_to(db: &Db, account_id: i64, external_id: &str) -> Provider {
        link(
            db,
            LinkProviderAccount {
                kind: "akahu".to_string(),
                external_id: external_id.to_string(),
                name: format!("Akahu — {external_id}"),
                new_account: None,
                existing_account_id: Some(account_id),
            },
        )
        .await
        .unwrap()
    }

    /// The rule pass a sync or file import runs once its rows have landed — the only thing
    /// that turns a source's label into a category now.
    async fn finish_import(db: &Db) {
        sure_app::rules::RuleService::new(std::sync::Arc::new(crate::store::SqliteStore::new(
            db.clone(),
        )))
        .categorize_new()
        .await
        .unwrap();
    }

    async fn imported_row(db: &Db, external_id: &str) -> sure_core::Transaction {
        imported_row_from(db, "akahu#1", external_id).await
    }

    async fn imported_row_from(
        db: &Db,
        provider: &str,
        external_id: &str,
    ) -> sure_core::Transaction {
        sqlx::query_as!(
            crate::transactions::TransactionRow,
            r#"SELECT id AS "id!", account_id, posted_at, amount_minor, currency_code, description,
                      merchant, merchant_id, notes, category_id, exclude_from_cashflow AS "exclude_from_cashflow!: bool",
                      linked_transaction_id, counterparty_account_id,
                      provider, external_id, external_data, categorized_by_rule_id,
                      ownership, person_id, created_at, updated_at
                 FROM transactions WHERE provider = ?1 AND external_id = ?2"#,
            provider,
            external_id
        )
        .fetch_one(db)
        .await
        .unwrap()
        .try_into()
        .unwrap()
    }

    fn enriched_row(external_id: &str, merchant: &str, category: &str, group: &str) -> ImportRow {
        ImportRow {
            external_id: external_id.to_string(),
            posted_at: "2026-01-05T09:30:00+00:00".to_string(),
            amount_minor: -450,
            currency_code: None,
            description: "Flat White".to_string(),
            merchant: Some(merchant.to_string()),
            external_data: Some(ExternalData {
                kind: Some("EFTPOS".to_string()),
                category: Some(category.to_string()),
                group: Some(group.to_string()),
                merchant: Some(merchant.to_string()),
                ..ExternalData::from_source("akahu")
            }),
            exclude_from_cashflow: false,
        }
    }

    /// The import itself files nothing: it records what the source said and creates the
    /// merchant, and the built-in rule that runs after it does the filing.
    #[tokio::test]
    async fn a_built_in_rule_files_an_import_by_its_source_category() {
        let db = test_db().await;
        let initial_categories = crate::categories::list(&db).await.unwrap();
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();

        import_transactions(
            &db,
            account.id,
            "NZD",
            "akahu#1",
            &[enriched_row(
                "trans_1",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            )],
        )
        .await
        .unwrap();
        let landed = imported_row(&db, "trans_1").await;
        assert_eq!(
            landed.category_id, None,
            "an import sets no category itself"
        );
        assert_eq!(
            landed
                .external_data
                .as_ref()
                .and_then(|d| d.category.as_deref()),
            Some("Cafes and restaurants")
        );

        finish_import(&db).await;
        let txn = imported_row(&db, "trans_1").await;
        let merchant_id = txn.merchant_id.expect("merchant should be resolved");
        let category_id = txn.category_id.expect("category should be resolved");
        let rule_id = txn.categorized_by_rule_id.expect("filed by a rule");
        let rule = crate::rules::get(&db, rule_id).await.unwrap();
        assert_eq!(rule.name, "Source category → Cafes and restaurants");
        assert_eq!(rule.priority, 1000, "after every rule a person writes");

        let cats = crate::categories::list(&db).await.unwrap();
        assert_eq!(cats.len(), initial_categories.len());
        let category = cats.iter().find(|c| c.id == category_id).unwrap();
        assert_eq!(category.name, "Cafes and restaurants");
        let parent_id = category
            .parent_id
            .expect("category should be nested under a group");
        let group = cats.iter().find(|c| c.id == parent_id).unwrap();
        assert_eq!(group.name, "Lifestyle");

        let merchant = crate::merchants::list(&db)
            .await
            .unwrap()
            .into_iter()
            .find(|m| m.id == merchant_id)
            .unwrap();
        assert_eq!(merchant.name, "The Roastery");
        // A source's label never becomes a merchant default; only a person sets those.
        assert_eq!(merchant.category_id, None);
    }

    /// A plain row with no enrichment: what a chunking test needs many of.
    fn plain_row(external_id: &str, currency_code: Option<&str>) -> ImportRow {
        ImportRow {
            external_id: external_id.to_string(),
            posted_at: "2026-01-05T09:30:00+00:00".to_string(),
            amount_minor: -125,
            currency_code: currency_code.map(str::to_string),
            description: "Bus fare".to_string(),
            merchant: None,
            external_data: None,
            exclude_from_cashflow: false,
        }
    }

    /// W-30: an import spanning several chunks writes every row, still dedupes, and reports
    /// the same (imported, skipped) counts row-at-a-time inserts did — the batching must be
    /// invisible in the result and visible only in the number of transactions.
    #[tokio::test]
    async fn a_multi_chunk_import_writes_every_row_and_still_dedupes() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        // Two full chunks and a partial one, so the last (short) `push_values` batch is
        // exercised alongside the full ones.
        let count = IMPORT_CHUNK_ROWS * 2 + 7;
        let rows: Vec<ImportRow> = (0..count)
            .map(|i| plain_row(&format!("chunked_{i}"), None))
            .collect();

        let (imported, skipped) = import_transactions(&db, account.id, "NZD", "akahu#1", &rows)
            .await
            .unwrap();
        assert_eq!((imported, skipped), (count as i64, 0));
        let stored = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM transactions WHERE provider=?1",
            "akahu#1"
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(stored, count as i64);

        // Re-importing the same export is still idempotent: `INSERT OR IGNORE` dedupes
        // inside a multi-row statement exactly as it did one row at a time.
        let (imported, skipped) = import_transactions(&db, account.id, "NZD", "akahu#1", &rows)
            .await
            .unwrap();
        assert_eq!((imported, skipped), (0, count as i64));
    }

    /// The chunk is the failure boundary: one transaction per chunk means a chunk that
    /// cannot be written rolls back whole, and the chunks already committed stay committed.
    /// (Which is safe precisely because a re-run dedupes — see the test above.)
    #[tokio::test]
    async fn a_failing_chunk_rolls_back_without_taking_the_earlier_ones_with_it() {
        // Foreign keys must actually be enforced for this, as they are in `connect`; the
        // shared `test_db` helper leaves SQLite's default (off).
        let options = sqlx::sqlite::SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let db = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        crate::migrate(&db).await.unwrap();
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();

        // A full first chunk, then a second chunk whose fifth row names a currency that does
        // not exist — an FK violation, which `OR IGNORE` does not suppress.
        let mut rows: Vec<ImportRow> = (0..IMPORT_CHUNK_ROWS)
            .map(|i| plain_row(&format!("good_{i}"), None))
            .collect();
        rows.extend((0..10).map(|i| plain_row(&format!("second_{i}"), None)));
        rows[IMPORT_CHUNK_ROWS + 5] = plain_row("second_5", Some("ZZZ"));

        let err = import_transactions(&db, account.id, "NZD", "akahu#1", &rows)
            .await
            .expect_err("a currency that does not exist cannot be written");
        // Not overload — a genuine constraint failure, and it must not be laundered into a
        // retryable 503.
        assert!(!err.is_overloaded(), "{err}");

        let committed = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM transactions WHERE external_id LIKE 'good_%'"
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(
            committed, IMPORT_CHUNK_ROWS as i64,
            "the chunk that succeeded should have committed"
        );
        let from_failed_chunk = sqlx::query_scalar!(
            "SELECT COUNT(*) FROM transactions WHERE external_id LIKE 'second_%'"
        )
        .fetch_one(&db)
        .await
        .unwrap();
        assert_eq!(
            from_failed_chunk, 0,
            "the failing chunk must roll back whole, not leave its first four rows behind"
        );
    }

    #[tokio::test]
    async fn import_does_not_overwrite_an_existing_merchants_category() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let user_category = crate::categories::create(
            &db,
            sure_core::SaveCategory {
                name: "My Own Coffee Budget".to_string(),
                parent_id: None,
                kind: sure_core::CategoryKind::Expense,
                color: None,
                icon: None,
                sort_order: 0,
            },
        )
        .await
        .unwrap();
        crate::merchants::create(
            &db,
            sure_core::SaveMerchant {
                name: "The Roastery".to_string(),
                category_id: Some(user_category.id),
                note: None,
            },
        )
        .await
        .unwrap();

        import_transactions(
            &db,
            account.id,
            "NZD",
            "akahu#1",
            &[enriched_row(
                "trans_3",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            )],
        )
        .await
        .unwrap();

        let merchant = crate::merchants::list(&db)
            .await
            .unwrap()
            .into_iter()
            .find(|m| m.name == "The Roastery")
            .unwrap();
        // Both the merchant and its newly imported transaction follow the user's default.
        assert_eq!(merchant.category_id, Some(user_category.id));
        let txn = imported_row(&db, "trans_3").await;
        assert_eq!(txn.category_id, Some(user_category.id));
    }

    #[tokio::test]
    async fn import_preserves_a_renamed_and_flattened_category() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let row = enriched_row(
            "trans_1",
            "The Roastery",
            "Cafes and restaurants",
            "Lifestyle",
        );
        import_transactions(&db, account.id, "NZD", "akahu#1", &[row])
            .await
            .unwrap();
        finish_import(&db).await;
        let first = imported_row(&db, "trans_1").await;
        let category_id = first.category_id.unwrap();
        let old_group = crate::categories::list(&db)
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.id == category_id)
            .unwrap()
            .parent_id
            .unwrap();
        crate::categories::update(
            &db,
            category_id,
            sure_core::SaveCategory {
                name: "Eating out".to_string(),
                parent_id: None,
                kind: CategoryKind::Expense,
                color: None,
                icon: None,
                sort_order: 0,
            },
        )
        .await
        .unwrap();
        crate::categories::delete(&db, old_group).await.unwrap();
        let before = serde_json::to_value(crate::categories::list(&db).await.unwrap()).unwrap();

        let rows = [
            enriched_row(
                "trans_1",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            ),
            enriched_row(
                "trans_2",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            ),
            enriched_row(
                "trans_3",
                "A New Cafe",
                "Cafes and restaurants",
                "Lifestyle",
            ),
        ];
        assert_eq!(
            import_transactions(&db, account.id, "NZD", "akahu#1", &rows)
                .await
                .unwrap(),
            (2, 1),
        );
        finish_import(&db).await;
        assert_eq!(
            imported_row(&db, "trans_2").await.category_id,
            Some(category_id),
            "a known merchant keeps the renamed category",
        );
        assert_eq!(
            imported_row(&db, "trans_3").await.category_id,
            Some(category_id)
        );
        assert_eq!(
            serde_json::to_value(crate::categories::list(&db).await.unwrap()).unwrap(),
            before,
            "neither the old group nor its category should be recreated",
        );
    }

    #[tokio::test]
    async fn import_does_not_reseed_deleted_or_unknown_categories() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        import_transactions(
            &db,
            account.id,
            "NZD",
            "akahu#1",
            &[enriched_row(
                "trans_1",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            )],
        )
        .await
        .unwrap();
        for category in crate::categories::list(&db).await.unwrap() {
            if category.parent_id.is_none() {
                crate::categories::delete(&db, category.id).await.unwrap();
            }
        }
        // Startup runs the migration runner again; completed setup must stay completed.
        crate::migrate(&db).await.unwrap();
        for external_id in ["trans_2", "trans_3"] {
            import_transactions(
                &db,
                account.id,
                "NZD",
                "akahu#1",
                &[
                    enriched_row(
                        external_id,
                        "The Roastery",
                        "Cafes and restaurants",
                        "Lifestyle",
                    ),
                    enriched_row(
                        &format!("{external_id}_new"),
                        "A New Cafe",
                        "Unseen category",
                        "Unseen group",
                    ),
                ],
            )
            .await
            .unwrap();
            assert_eq!(imported_row(&db, external_id).await.category_id, None);
        }
        assert!(crate::categories::list(&db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn import_respects_an_explicitly_cleared_merchant_default() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        crate::merchants::create(
            &db,
            sure_core::SaveMerchant {
                name: "The Roastery".to_string(),
                category_id: None,
                note: None,
            },
        )
        .await
        .unwrap();
        let rows = [
            enriched_row(
                "trans_1",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            ),
            enriched_row(
                "trans_2",
                "The Roastery",
                "Cafes and restaurants",
                "Lifestyle",
            ),
        ];
        import_transactions(&db, account.id, "NZD", "akahu#1", &rows)
            .await
            .unwrap();
        for external_id in ["trans_1", "trans_2"] {
            assert_eq!(imported_row(&db, external_id).await.category_id, None);
        }
    }
    /// A person's rule beats a built-in one, and a label nothing maps stays uncategorised.
    #[tokio::test]
    async fn a_persons_rule_runs_before_the_built_in_ones() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let target = crate::categories::find(&db, "Education", None)
            .await
            .unwrap()
            .unwrap();
        let rule = crate::rules::create(
            &db,
            serde_json::from_value(json!({
                "name": "Haircuts are an education", "priority": 0, "stop_on_match": true,
                "expression": "contains(lower(external_data.category), 'haircut')",
                "set_category_id": target.id
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        let rows = [
            enriched_row("mine", "A Barber", "Haircuts and treatments", "Appearance"),
            enriched_row(
                "built_in",
                "A New Cafe",
                "Cafes and restaurants",
                "Lifestyle",
            ),
            enriched_row("unknown", "Unknown Shop", "Unseen label", "Unseen group"),
        ];
        import_transactions(&db, account.id, "NZD", "akahu#1", &rows)
            .await
            .unwrap();
        finish_import(&db).await;

        let mine = imported_row(&db, "mine").await;
        assert_eq!(mine.category_id, Some(target.id));
        assert_eq!(mine.categorized_by_rule_id, Some(rule.id));
        let built_in = imported_row(&db, "built_in").await;
        assert_ne!(built_in.category_id, None);
        assert_ne!(built_in.categorized_by_rule_id, Some(rule.id));
        assert_eq!(imported_row(&db, "unknown").await.category_id, None);
    }

    /// A row imported before `external_data` existed fills it in when its source sends it
    /// again — and only then: once recorded it is never rewritten, and the row still counts
    /// as skipped.
    #[tokio::test]
    async fn a_refetch_fills_in_missing_external_data_once() {
        let db = test_db().await;
        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        let mut bare = enriched_row("trans_1", "The Roastery", "Bakeries", "Food");
        bare.external_data = None;
        import_transactions(&db, account.id, "NZD", "akahu#1", &[bare])
            .await
            .unwrap();
        assert_eq!(imported_row(&db, "trans_1").await.external_data, None);

        let first = enriched_row("trans_1", "The Roastery", "Bakeries", "Food");
        assert_eq!(
            import_transactions(
                &db,
                account.id,
                "NZD",
                "akahu#1",
                std::slice::from_ref(&first)
            )
            .await
            .unwrap(),
            (0, 1),
        );
        assert_eq!(
            imported_row(&db, "trans_1").await.external_data,
            first.external_data
        );

        let changed = enriched_row(
            "trans_1",
            "The Roastery",
            "Cafes and restaurants",
            "Lifestyle",
        );
        import_transactions(&db, account.id, "NZD", "akahu#1", &[changed])
            .await
            .unwrap();
        assert_eq!(
            imported_row(&db, "trans_1").await.external_data,
            first.external_data,
            "recorded external data is not rewritten",
        );

        // Another provider's row with the same external id is a different transaction.
        let other = enriched_row("trans_1", "The Roastery", "Pharmacies", "Health");
        import_transactions(&db, account.id, "NZD", "akahu#2", &[other])
            .await
            .unwrap();
        assert_eq!(
            imported_row_from(&db, "akahu#1", "trans_1")
                .await
                .external_data,
            first.external_data
        );
    }

    /// The upgrade on a consolidated category tree: labels whose own category was folded into
    /// a summary one share a single built-in rule pointing at it, which files them.
    #[tokio::test]
    async fn the_upgrade_groups_labels_by_their_consolidated_destination() {
        let db = crate::connect("sqlite::memory:").await.unwrap();
        let previous = sqlx::migrate::Migrator {
            migrations: std::borrow::Cow::Owned(
                crate::MIGRATOR
                    .iter()
                    .filter(|m| m.version < 58)
                    .cloned()
                    .collect(),
            ),
            ..sqlx::migrate::Migrator::DEFAULT
        };
        previous.run(&db).await.unwrap();
        let lifestyle = crate::categories::find(&db, "Lifestyle", None)
            .await
            .unwrap()
            .unwrap();
        crate::categories::delete(&db, lifestyle.id).await.unwrap();
        let eating_out = crate::categories::create(
            &db,
            sure_core::SaveCategory {
                name: "Eating out".into(),
                parent_id: None,
                kind: CategoryKind::Expense,
                color: None,
                icon: None,
                sort_order: 0,
            },
        )
        .await
        .unwrap();
        let before = crate::categories::list(&db).await.unwrap().len();
        crate::migrate(&db).await.unwrap();
        assert_eq!(crate::categories::list(&db).await.unwrap().len(), before);

        let rules: Vec<_> = crate::rules::list(&db)
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.set_category_id == Some(eating_out.id))
            .collect();
        assert_eq!(rules.len(), 1, "one rule per destination");
        assert_eq!(rules[0].name, "Source category → Eating out");
        for label in ["'cafes and restaurants'", "'fast food stores'"] {
            assert!(rules[0].expression.contains(label), "{label}");
        }

        let account = crate::accounts::create(&db, new_account_input("Everyday"))
            .await
            .unwrap();
        import_transactions(
            &db,
            account.id,
            "NZD",
            "akahu#1",
            &[enriched_row(
                "trans_1",
                "A Burger Bar",
                "Fast food stores",
                "Lifestyle",
            )],
        )
        .await
        .unwrap();
        finish_import(&db).await;
        assert_eq!(
            imported_row(&db, "trans_1").await.category_id,
            Some(eating_out.id)
        );
    }
}
