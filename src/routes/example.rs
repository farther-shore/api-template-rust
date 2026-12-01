//! A protected example resource.

use axum::routing::post;
use axum::Router;
use farthershore_backend::{Caller, Usage};
use serde::{Deserialize, Serialize};

use crate::domain::Greeting;
use crate::error::{ApiError, Json};
use crate::state::AppState;

/// The routes of this resource. They are mounted behind the Farther Shore
/// layer.
pub fn router() -> Router<AppState> {
    Router::new().route("/v1/example", post(create))
}

#[derive(Deserialize)]
struct ExampleRequest {
    message: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExampleResponse {
    message: String,
    member_id: String,
    org: String,
    plan_id: Option<String>,
}

/// A route for signed-in members. Taking a `Caller` means it only runs for a
/// verified request that carries one. It reports one unit of usage on the
/// `example_units` meter, which rides the response with no extra network
/// call.
async fn create(
    fs: Caller,
    Json(request): Json<ExampleRequest>,
) -> Result<axum::Json<ExampleResponse>, ApiError> {
    let member_id = fs.require_member()?.to_owned();
    let greeting = match request.message {
        Some(message) => Greeting::parse(&message)?,
        None => Greeting::default(),
    };

    fs.report(Usage::meter("example_units").value("example_units", 1))
        .await?;

    Ok(axum::Json(ExampleResponse {
        message: greeting.as_str().to_owned(),
        member_id,
        org: fs.org_id().to_owned(),
        plan_id: fs.claims().compiled_plan_id.clone(),
    }))
}
