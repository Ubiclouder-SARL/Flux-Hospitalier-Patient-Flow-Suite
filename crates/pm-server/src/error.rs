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
    /// Rate/throttle rejection. Distinct from `Blocked` (a business rule) so the
    /// client can surface "too many attempts, wait" and honour `Retry-After`.
    TooManyRequests(&'static str, String),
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
            ApiError::TooManyRequests(code, _) => *code,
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
            | ApiError::TooManyRequests(_, m)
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
            ApiError::TooManyRequests(_, _) => StatusCode::TOO_MANY_REQUESTS,
            ApiError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };

        // A raw `sqlx::Error` names tables, columns, constraints and pool
        // internals. That detail belongs in the operator's log, never in the
        // response: it maps the schema for an attacker and carries nothing the
        // caller can act on. The stable `internal` code still lets the client
        // localise the reason; only the free-text detail is withheld.
        let message = match &self {
            ApiError::Internal(msg) => {
                tracing::error!(%msg, "request failed");
                "internal error".to_string()
            }
            other => other.message().to_owned(),
        };

        (
            status,
            axum::Json(ErrorBody {
                code: self.code(),
                message,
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::response::IntoResponse;

    /// The whole point of the error boundary: a database failure carries raw
    /// schema detail (table, column, constraint, pool internals) that must
    /// never reach the client. The response keeps a stable `internal` code and
    /// a generic message; the detail stays in the log.
    #[tokio::test]
    async fn internal_errors_never_leak_detail_to_the_client() {
        let leaked = "relation \"patients\" does not exist (pool timed out)";
        let resp = ApiError::Internal(leaked.to_string()).into_response();

        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();

        assert!(
            text.contains("\"internal\""),
            "stable code must survive: {text}"
        );
        assert!(
            !text.contains("patients") && !text.contains("pool timed out"),
            "raw sqlx detail leaked to the client: {text}"
        );
        assert!(
            text.contains("internal error"),
            "generic message expected: {text}"
        );
    }

    /// A non-internal error keeps its actionable message — only `Internal` is
    /// scrubbed, so a validation reason the caller can act on is preserved.
    #[tokio::test]
    async fn client_errors_keep_their_message() {
        let resp = ApiError::BadRequest("the reference is required".into()).into_response();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
            .await
            .unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(text.contains("the reference is required"), "{text}");
    }
}
