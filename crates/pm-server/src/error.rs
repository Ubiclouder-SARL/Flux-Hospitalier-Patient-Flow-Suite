//! API errors.
//!
//! Every error carries a stable machine code so the client can translate the
//! message into French, English or German instead of displaying a raw string.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

#[derive(Debug)]
pub enum ApiError {
    BadRequest(String),
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    Conflict(String),
    /// A well-formed request refused by a rule the caller can act on. Unlike the
    /// variants above, the code is chosen by the call site rather than fixed per
    /// variant, so the client can localise the reason and point at what would
    /// unblock it instead of pattern-matching prose.
    Blocked(&'static str, String),
    Internal(String),
}

#[derive(Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        match self {
            ApiError::BadRequest(_) => "bad_request",
            ApiError::Unauthorized(_) => "unauthorized",
            ApiError::Forbidden(_) => "forbidden",
            ApiError::NotFound(_) => "not_found",
            ApiError::Conflict(_) => "conflict",
            ApiError::Blocked(code, _) => *code,
            ApiError::Internal(_) => "internal",
        }
    }

    pub fn message(&self) -> &str {
        match self {
            ApiError::BadRequest(m)
            | ApiError::Unauthorized(m)
            | ApiError::Forbidden(m)
            | ApiError::NotFound(m)
            | ApiError::Conflict(m)
            | ApiError::Blocked(_, m)
            | ApiError::Internal(m) => m,
        }
    }

    pub fn required<T>(result: Option<T>, what: &str) -> Result<T, Self> {
        result.ok_or_else(|| ApiError::NotFound(format!("{what} was not found")))
    }

    /// Reject a request when a condition is not met.
    pub fn ensure(
        condition: bool,
        kind: impl FnOnce(String) -> Self,
        message: impl Into<String>,
    ) -> Result<(), Self> {
        if condition {
            Ok(())
        } else {
            Err(kind(message.into()))
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self {
            ApiError::BadRequest(_) => StatusCode::BAD_REQUEST,
            ApiError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            ApiError::Forbidden(_) => StatusCode::FORBIDDEN,
            ApiError::NotFound(_) => StatusCode::NOT_FOUND,
            ApiError::Conflict(_) => StatusCode::CONFLICT,
            ApiError::Blocked(_, _) => StatusCode::CONFLICT,
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };

        if let ApiError::Internal(msg) = &self {
            tracing::error!(%msg, "request failed");
        }

        (
            status,
            axum::Json(ErrorBody {
                code: self.code(),
                message: self.message().to_owned(),
            }),
        )
            .into_response()
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => ApiError::NotFound("record not found".into()),
            other => ApiError::Internal(other.to_string()),
        }
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
