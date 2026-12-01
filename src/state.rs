//! What handlers share.

use std::sync::Arc;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use farthershore_backend::{Client, Context};
use sqlx::postgres::PgPool;

use crate::database::Databases;
use crate::error::ApiError;

/// What every handler can reach. Built once at startup and cloned per
/// request; add your other clients here.
#[derive(Clone, Debug)]
pub struct AppState {
    /// Verifies requests and reports usage.
    pub fs: Client,
    /// One database pool per environment.
    pub databases: Arc<Databases>,
}

/// The database of the environment the request was verified for. Take it as
/// a handler argument on any route behind the Farther Shore layer:
/// production and each preview get their own pool, and an environment with
/// no database configured is answered with a 500, never with another
/// environment's data.
#[derive(Debug)]
pub struct Database(pub PgPool);

impl FromRequestParts<AppState> for Database {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let fs = Context::from_request_parts(parts, state).await?;
        Ok(Self(state.databases.for_environment(fs.environment())?))
    }
}
