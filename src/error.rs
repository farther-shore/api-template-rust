//! The one error type handlers return, and how it becomes a response.

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use farthershore_backend::ErrorCode;
use serde_json::json;

use crate::database::DatabaseError;
use crate::domain::InvalidGreeting;

/// This API's own error codes, beside the SDK's [`ErrorCode`]s.
const INVALID_BODY: &str = "invalid_body";
const INVALID_MESSAGE: &str = "invalid_message";

/// The one error type handlers return. Each variant knows its status and its
/// stable `error` code; anything unexpected becomes a 500 whose cause is
/// logged and never sent to the caller.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The request was refused by Farther Shore: no caller, a missing
    /// permission, and so on. The SDK decides the status and the code.
    #[error(transparent)]
    Refused(#[from] farthershore_backend::Error),

    /// Usage could not be recorded.
    #[error("usage was not recorded: {0}")]
    Usage(#[from] farthershore_backend::ReportError),

    /// The request's environment has no usable database.
    #[error(transparent)]
    Database(#[from] DatabaseError),

    /// A query failed.
    #[error("database query failed: {0}")]
    Query(#[from] sqlx::Error),

    /// The body could not be read, usually because it is over the size limit.
    #[error("unreadable request body: {0}")]
    Body(#[from] BytesRejection),

    /// The body is not the JSON this route expects.
    #[error("invalid request body: {0}")]
    InvalidJson(#[from] serde_json::Error),

    /// The request is well formed but breaks a rule of the business.
    #[error(transparent)]
    InvalidGreeting(#[from] InvalidGreeting),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message) = match &self {
            Self::Refused(refused) => return refused.clone().into_response(),
            Self::Usage(_) | Self::Database(_) | Self::Query(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorCode::InternalError.as_str(),
                None,
            ),
            Self::Body(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => (
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorCode::BodyTooLarge.as_str(),
                None,
            ),
            Self::Body(rejection) => (rejection.status(), INVALID_BODY, None),
            Self::InvalidJson(_) => (
                StatusCode::BAD_REQUEST,
                ErrorCode::InvalidJson.as_str(),
                None,
            ),
            Self::InvalidGreeting(reason) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                INVALID_MESSAGE,
                Some(reason.to_string()),
            ),
        };
        if status.is_server_error() {
            tracing::error!(error = %self, "request failed");
        }
        let body = match message {
            Some(message) => json!({ "error": code, "message": message }),
            None => json!({ "error": code }),
        };
        (status, axum::Json(body)).into_response()
    }
}

/// A JSON request body. Unlike `axum::Json`, a body that is too large or is
/// not the expected JSON is answered in this API's error shape, and an empty
/// body reads as `{}` so every field can be optional.
#[derive(Debug)]
pub struct Json<T>(pub T);

impl<S, T> FromRequest<S> for Json<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let body = Bytes::from_request(request, state).await?;
        let body = if body.is_empty() {
            &b"{}"[..]
        } else {
            &body[..]
        };
        Ok(Self(serde_json::from_slice(body)?))
    }
}
