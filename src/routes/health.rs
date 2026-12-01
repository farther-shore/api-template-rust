//! Liveness and readiness probes.

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;

use crate::state::AppState;

/// Probes for the host. They sit outside the Farther Shore layer: the host
/// calls them directly, not through the gateway.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/healthz", get(live))
        .route("/readyz", get(ready))
}

#[derive(Serialize)]
struct Live {
    ok: bool,
}

#[derive(Serialize)]
struct Ready {
    ready: bool,
}

/// Liveness: the process is running. It never depends on anything else, so a
/// platform outage cannot make the host restart a healthy process.
async fn live() -> Json<Live> {
    Json(Live { ok: true })
}

/// Readiness: the SDK has loaded its configuration. It stays ready through a
/// later platform outage, so the host does not take a serving replica out of
/// rotation for something a restart cannot fix.
async fn ready(State(state): State<AppState>) -> (StatusCode, Json<Ready>) {
    let ready = state.fs.is_ready();
    let status = if ready {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (status, Json(Ready { ready }))
}
