use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
    pub details: Option<Value>,
    pub headers: Vec<(String, String)>,
}

impl ApiError {
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status,
            code: code.into(),
            message: message.into(),
            details: None,
            headers: Vec::new(),
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new(400, "BAD_REQUEST", message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(401, "UNAUTHORIZED", message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(403, "FORBIDDEN", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(404, "NOT_FOUND", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(409, "CONFLICT", message)
    }

    pub fn payload_too_large(message: impl Into<String>) -> Self {
        Self::new(413, "PAYLOAD_TOO_LARGE", message)
    }

    pub fn unsupported_media_type(message: impl Into<String>) -> Self {
        Self::new(415, "UNSUPPORTED_MEDIA_TYPE", message)
    }

    pub fn unprocessable(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(422, code, message)
    }

    pub fn validation(message: impl Into<String>, field: &str) -> Self {
        Self::new(422, "VALIDATION_ERROR", message).with_details(json!({ "field": field }))
    }

    pub fn my_number_prohibited() -> Self {
        Self::new(
            422,
            "MY_NUMBER_PROHIBITED",
            "Japanese My Number (Individual Number) data is strictly prohibited on this platform.",
        )
        .with_details(json!({ "policy": "strictly_prohibited" }))
    }

    pub fn rate_limited(retry_after_secs: u64, limit: u32, reset_epoch_secs: u64) -> Self {
        Self::new(
            429,
            "RATE_LIMIT_EXCEEDED",
            "Rate limit exceeded. Please retry later.",
        )
        .with_header("Retry-After", retry_after_secs.to_string())
        .with_header("X-RateLimit-Limit", limit.to_string())
        .with_header("X-RateLimit-Remaining", "0")
        .with_header("X-RateLimit-Reset", reset_epoch_secs.to_string())
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(500, "INTERNAL_SERVER_ERROR", message)
    }

    pub fn to_json_body(&self) -> Value {
        let mut err_obj = serde_json::Map::new();
        err_obj.insert("code".to_string(), Value::String(self.code.clone()));
        err_obj.insert("message".to_string(), Value::String(self.message.clone()));
        if let Some(details) = &self.details {
            err_obj.insert("details".to_string(), details.clone());
        }
        json!({ "error": Value::Object(err_obj) })
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{} {}] {}", self.status, self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<rusqlite::Error> for ApiError {
    fn from(_err: rusqlite::Error) -> Self {
        // Never leak SQLite schema or row values in HTTP responses
        ApiError::internal("Database operation failed")
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
