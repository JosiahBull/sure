use std::collections::HashMap;

use sure_core::{AppError, AppResult};
pub use sure_core::{Goal, SaveGoal};

use crate::Db;

#[derive(Debug)]
struct GoalRow {
    id: i64,
    name: String,
    target_minor: i64,
    target_date: String,
    return_bps: i64,
    sort_order: i64,
    created_at: String,
    updated_at: String,
}

impl GoalRow {
    fn into_goal(self, account_ids: Vec<i64>) -> Goal {
        Goal {
            id: self.id,
            name: self.name,
            target_minor: self.target_minor,
            target_date: self.target_date,
            return_bps: self.return_bps,
            account_ids,
            sort_order: self.sort_order,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn list(db: &Db) -> AppResult<Vec<Goal>> {
    let rows = sqlx::query_as!(
        GoalRow,
        r#"SELECT id AS "id!", name, target_minor, target_date, return_bps, sort_order,
                  created_at, updated_at
             FROM goals ORDER BY sort_order, target_date, id"#
    )
    .fetch_all(db)
    .await?;
    let links =
        sqlx::query!("SELECT goal_id, account_id FROM goal_accounts ORDER BY goal_id, account_id")
            .fetch_all(db)
            .await?;
    let mut by_goal: HashMap<i64, Vec<i64>> = HashMap::new();
    for l in links {
        by_goal.entry(l.goal_id).or_default().push(l.account_id);
    }
    Ok(rows
        .into_iter()
        .map(|r| {
            let ids = by_goal.remove(&r.id).unwrap_or_default();
            r.into_goal(ids)
        })
        .collect())
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn get(db: &Db, id: i64) -> AppResult<Goal> {
    let row = sqlx::query_as!(
        GoalRow,
        r#"SELECT id AS "id!", name, target_minor, target_date, return_bps, sort_order,
                  created_at, updated_at
             FROM goals WHERE id = ?1"#,
        id
    )
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound("goal"))?;
    let ids = sqlx::query_scalar!(
        "SELECT account_id FROM goal_accounts WHERE goal_id = ?1 ORDER BY account_id",
        id
    )
    .fetch_all(db)
    .await?;
    Ok(row.into_goal(ids))
}

/// Replace a goal's account links with `ids`, inside the caller's transaction.
async fn set_accounts(
    txn: &mut sqlx::SqliteConnection,
    goal_id: i64,
    ids: &[i64],
) -> AppResult<()> {
    sqlx::query!("DELETE FROM goal_accounts WHERE goal_id = ?1", goal_id)
        .execute(&mut *txn)
        .await?;
    for account_id in ids {
        sqlx::query!(
            "INSERT OR IGNORE INTO goal_accounts (goal_id, account_id) VALUES (?1, ?2)",
            goal_id,
            account_id
        )
        .execute(&mut *txn)
        .await
        .map_err(map_fk)?;
    }
    Ok(())
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn create(db: &Db, input: SaveGoal) -> AppResult<Goal> {
    input.validate()?;
    let name = input.name.trim();
    let target_minor = i64::from(input.target_minor);
    let target_date = input.target_date.to_string();
    let mut txn = db.begin().await?;
    let id = sqlx::query_scalar!(
        r#"INSERT INTO goals (name, target_minor, target_date, return_bps, sort_order)
           VALUES (?1, ?2, ?3, ?4, ?5) RETURNING id AS "id!""#,
        name,
        target_minor,
        target_date,
        input.return_bps,
        input.sort_order
    )
    .fetch_one(&mut *txn)
    .await?;
    set_accounts(&mut txn, id, &input.account_ids).await?;
    txn.commit().await?;
    get(db, id).await
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn update(db: &Db, id: i64, input: SaveGoal) -> AppResult<Goal> {
    input.validate()?;
    let name = input.name.trim();
    let target_minor = i64::from(input.target_minor);
    let target_date = input.target_date.to_string();
    let mut txn = db.begin().await?;
    let res = sqlx::query!(
        "UPDATE goals SET name=?2, target_minor=?3, target_date=?4, return_bps=?5, sort_order=?6,
            updated_at=strftime('%Y-%m-%dT%H:%M:%fZ','now')
         WHERE id=?1",
        id,
        name,
        target_minor,
        target_date,
        input.return_bps,
        input.sort_order
    )
    .execute(&mut *txn)
    .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("goal"));
    }
    set_accounts(&mut txn, id, &input.account_ids).await?;
    txn.commit().await?;
    get(db, id).await
}

#[tracing::instrument(level = "debug", skip_all)]
pub async fn delete(db: &Db, id: i64) -> AppResult<()> {
    let res = sqlx::query!("DELETE FROM goals WHERE id = ?1", id)
        .execute(db)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("goal"));
    }
    Ok(())
}

// `sqlx::Error` is `#[non_exhaustive]` upstream, so a catch-all is the only option here
// (CLAUDE.md rule 2's escape hatch).
#[allow(clippy::wildcard_enum_match_arm)]
fn map_fk(e: sqlx::Error) -> AppError {
    match e {
        sqlx::Error::Database(ref db) if db.is_foreign_key_violation() => {
            AppError::validation("one of the goal's accounts does not exist")
        }
        other => AppError::from(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;
    use sure_core::{IsoDate, Money};

    async fn test_db() -> Db {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        crate::migrate(&pool).await.unwrap();
        pool
    }

    async fn account(db: &Db, name: &str) -> i64 {
        sqlx::query_scalar!(
            r#"INSERT INTO accounts (name, kind, currency_code, ownership)
               VALUES (?1, 'savings', 'NZD', 'joint') RETURNING id AS "id!""#,
            name
        )
        .fetch_one(db)
        .await
        .unwrap()
    }

    fn save(accounts: Vec<i64>) -> SaveGoal {
        SaveGoal {
            name: " Retire early ".to_string(),
            target_minor: Money::new(2_000_000_00).unwrap(),
            target_date: IsoDate::parse("2037-03-01").unwrap(),
            return_bps: 500,
            account_ids: accounts,
            sort_order: 0,
        }
    }

    #[tokio::test]
    async fn a_goal_round_trips_with_its_accounts() {
        let db = test_db().await;
        let (a, b) = (
            account(&db, "Savings").await,
            account(&db, "Brokerage").await,
        );
        let goal = create(&db, save(vec![b, a, a])).await.unwrap();
        assert_eq!(goal.name, "Retire early");
        assert_eq!(goal.target_date, "2037-03-01");
        assert_eq!(goal.account_ids, vec![a, b]);

        let mut changed = save(vec![b]);
        changed.return_bps = 0;
        let goal = update(&db, goal.id, changed).await.unwrap();
        assert_eq!((goal.return_bps, goal.account_ids.clone()), (0, vec![b]));
        assert_eq!(list(&db).await.unwrap(), vec![goal.clone()]);

        delete(&db, goal.id).await.unwrap();
        assert!(matches!(
            get(&db, goal.id).await,
            Err(AppError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn an_unknown_account_is_a_validation_error_and_writes_nothing() {
        let db = test_db().await;
        let err = create(&db, save(vec![999])).await.unwrap_err();
        assert!(matches!(err, AppError::Validation(_)), "got {err:?}");
        assert!(list(&db).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn deleting_an_account_drops_it_from_the_goal() {
        let db = test_db().await;
        let (a, b) = (
            account(&db, "Savings").await,
            account(&db, "Brokerage").await,
        );
        let goal = create(&db, save(vec![a, b])).await.unwrap();
        sqlx::query!("DELETE FROM accounts WHERE id = ?1", a)
            .execute(&db)
            .await
            .unwrap();
        assert_eq!(get(&db, goal.id).await.unwrap().account_ids, vec![b]);
    }

    #[tokio::test]
    async fn updating_a_missing_goal_is_not_found() {
        let db = test_db().await;
        let a = account(&db, "Savings").await;
        assert!(matches!(
            update(&db, 42, save(vec![a])).await,
            Err(AppError::NotFound(_))
        ));
    }
}
