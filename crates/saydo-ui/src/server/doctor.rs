use super::runtime::CellRuntime;
use crate::doctor::{DoctorReport, run_doctor};
use crate::error::UiError;
use crate::state::AppState;
use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/api/doctor", post(post_run_doctor))
}

async fn post_run_doctor(State(rt): State<CellRuntime>) -> Result<Json<DoctorReport>, UiError> {
    let cell = rt.active_cell().await;
    Ok(Json(run_doctor(&cell, true).await))
}
