use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use utoipa::IntoParams;

use crate::compute;
use crate::error::AppResult;
use crate::extract::Json;
use crate::state::AppState;

// The domain types live in sure-core; re-export so the OpenAPI registration resolves.
pub use sure_core::{Goal, GoalMonth, GoalProgress, SaveGoal};

// OTEL span names for this module's handlers.
const GOALS_LIST: &str = "goals.list";
const GOALS_GET: &str = "goals.get";
const GOALS_CREATE: &str = "goals.create";
const GOALS_UPDATE: &str = "goals.update";
const GOALS_DELETE: &str = "goals.delete";
const GOALS_PROGRESS: &str = "goals.progress";
const GOALS_PREVIEW: &str = "goals.preview";

/// List every savings goal.
#[utoipa::path(get, path = "/api/goals", tag = "goals",
    responses((status = 200, body = [Goal])))]
#[tracing::instrument(
    name = GOALS_LIST,
    level = "debug",
    skip_all,
    ret(level = tracing::Level::DEBUG),
    err(level = tracing::Level::WARN),
)]
pub async fn list(State(st): State<AppState>) -> AppResult<Json<Vec<Goal>>> {
    Ok(Json(st.goals.list().await?))
}

/// Fetch one goal.
#[utoipa::path(get, path = "/api/goals/{id}", tag = "goals", params(("id" = i64, Path,)),
    responses((status = 200, body = Goal), (status = 404, body = crate::error::ErrorBody)))]
#[tracing::instrument(
    name = GOALS_GET,
    level = "debug",
    skip_all,
    fields(goal_id = %id),
    ret(level = tracing::Level::DEBUG),
    err(level = tracing::Level::WARN),
)]
pub async fn get_one(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<Json<Goal>> {
    Ok(Json(st.goals.get(id).await?))
}

/// Add a goal.
#[utoipa::path(post, path = "/api/goals", tag = "goals", request_body = SaveGoal,
    responses((status = 201, body = Goal), (status = 422, body = crate::error::ErrorBody)))]
#[tracing::instrument(
    name = GOALS_CREATE,
    level = "debug",
    skip_all,
    ret(level = tracing::Level::DEBUG),
    err(level = tracing::Level::WARN),
)]
pub async fn create(
    State(st): State<AppState>,
    Json(input): Json<SaveGoal>,
) -> AppResult<(StatusCode, Json<Goal>)> {
    Ok((StatusCode::CREATED, Json(st.goals.create(input).await?)))
}

/// Change a goal, replacing its accounts with the ones given.
#[utoipa::path(put, path = "/api/goals/{id}", tag = "goals", params(("id" = i64, Path,)),
    request_body = SaveGoal,
    responses((status = 200, body = Goal), (status = 404, body = crate::error::ErrorBody),
              (status = 422, body = crate::error::ErrorBody)))]
#[tracing::instrument(
    name = GOALS_UPDATE,
    level = "debug",
    skip_all,
    fields(goal_id = %id),
    ret(level = tracing::Level::DEBUG),
    err(level = tracing::Level::WARN),
)]
pub async fn update(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<SaveGoal>,
) -> AppResult<Json<Goal>> {
    Ok(Json(st.goals.update(id, input).await?))
}

/// Delete a goal. Its accounts are untouched.
#[utoipa::path(delete, path = "/api/goals/{id}", tag = "goals", params(("id" = i64, Path,)),
    responses((status = 204), (status = 404, body = crate::error::ErrorBody)))]
#[tracing::instrument(
    name = GOALS_DELETE,
    level = "debug",
    skip_all,
    fields(goal_id = %id),
    ret(level = tracing::Level::DEBUG),
    err(level = tracing::Level::WARN),
)]
pub async fn delete(State(st): State<AppState>, Path(id): Path<i64>) -> AppResult<StatusCode> {
    st.goals.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProgressQuery {
    /// Complete months of history before the current one (1 to 120, default 12).
    pub months: Option<u32>,
}

/// How a goal is tracking: saved so far, and each month's cash left over against what it
/// needed.
#[utoipa::path(get, path = "/api/goals/{id}/progress", tag = "goals",
    params(("id" = i64, Path,), ProgressQuery),
    responses((status = 200, body = GoalProgress), (status = 404, body = crate::error::ErrorBody),
        // Same `overloaded` envelope as every other "busy" answer — see `reports::net_worth`.
        (status = 503, description = "every compute slot is busy; retry after `Retry-After`",
            body = crate::error::ErrorBody)))]
#[tracing::instrument(
    name = GOALS_PROGRESS,
    level = "debug",
    skip_all,
    fields(goal_id = %id, query = ?q),
    // No `ret`: an opaque `Response`, as in `reports::net_worth`.
    err(level = tracing::Level::WARN),
)]
pub async fn progress(
    State(st): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<ProgressQuery>,
) -> AppResult<Response> {
    let months = q.months.unwrap_or(sure_app::goals::DEFAULT_HISTORY_MONTHS);
    let inputs = st.goals.progress_inputs(id, months).await?;

    // The net-worth and money-flow arithmetic, so it gets a compute slot like those reports.
    let Some(_slot) = compute::try_slot() else {
        return Ok(compute::shed(GOALS_PROGRESS));
    };
    let progress = st
        .shutdown
        .spawn_blocking(move || sure_app::goals::GoalService::progress_from(inputs))
        .await
        .map_err(|e| compute::joined(e, GOALS_PROGRESS))?;

    Ok(Json(progress).into_response())
}

/// How an unsaved goal would be tracking — the goal editor's live figures. Nothing is stored;
/// the body is validated as a save would be. The goal in the answer has id `0`.
#[utoipa::path(post, path = "/api/goals/preview", tag = "goals", params(ProgressQuery),
    request_body = SaveGoal,
    responses((status = 200, body = GoalProgress), (status = 422, body = crate::error::ErrorBody),
        (status = 503, description = "every compute slot is busy; retry after `Retry-After`",
            body = crate::error::ErrorBody)))]
#[tracing::instrument(
    name = GOALS_PREVIEW,
    level = "debug",
    skip_all,
    fields(query = ?q),
    err(level = tracing::Level::WARN),
)]
pub async fn preview(
    State(st): State<AppState>,
    Query(q): Query<ProgressQuery>,
    Json(input): Json<SaveGoal>,
) -> AppResult<Response> {
    let months = q.months.unwrap_or(sure_app::goals::DEFAULT_HISTORY_MONTHS);
    let inputs = st.goals.preview_inputs(input, months).await?;
    let Some(_slot) = compute::try_slot() else {
        return Ok(compute::shed(GOALS_PREVIEW));
    };
    let progress = st
        .shutdown
        .spawn_blocking(move || sure_app::goals::GoalService::progress_from(inputs))
        .await
        .map_err(|e| compute::joined(e, GOALS_PREVIEW))?;
    Ok(Json(progress).into_response())
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/goals", get(list).post(create))
        .route("/goals/{id}", get(get_one).put(update).delete(delete))
        .route("/goals/{id}/progress", get(progress))
        .route("/goals/preview", post(preview))
}
