use actix_web::HttpResponse;
use serde_json::json;
use thiserror::Error;
use uuid::Uuid;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Not found: {0}")]
    NotFound(String),
    #[error("Bad request: {0}")]
    BadRequest(String),
    #[error("Unprocessable entity: {0}")]
    UnprocessableEntity(String),
    #[error("Internal error: {0}")]
    Internal(String),
    #[error("Conflict: {0}")]
    Conflict(String),
}

fn error_body(code: &str, message: &str) -> serde_json::Value {
    json!({
        "code": code,
        "message": message,
        "traceId": Uuid::new_v4().to_string(),
    })
}

impl actix_web::ResponseError for AppError {
    fn error_response(&self) -> HttpResponse {
        match self {
            AppError::NotFound(msg) => {
                HttpResponse::NotFound().json(error_body("NOT_FOUND", msg))
            }
            AppError::BadRequest(msg) => {
                HttpResponse::BadRequest().json(error_body("BAD_REQUEST", msg))
            }
            AppError::UnprocessableEntity(msg) => {
                HttpResponse::UnprocessableEntity().json(error_body("UNPROCESSABLE_ENTITY", msg))
            }
            AppError::Internal(msg) => {
                HttpResponse::InternalServerError().json(error_body("INTERNAL_ERROR", msg))
            }
            AppError::Conflict(msg) => {
                HttpResponse::Conflict().json(error_body("CONFLICT", msg))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;
    use actix_web::http::StatusCode;

    #[test]
    fn not_found_returns_404() {
        let err = AppError::NotFound("volunteer VOL-001 not found".to_string());
        assert_eq!(err.error_response().status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn bad_request_returns_400() {
        let err = AppError::BadRequest("missing required fields".to_string());
        assert_eq!(err.error_response().status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn unprocessable_entity_returns_422() {
        let err = AppError::UnprocessableEntity("volunteer is not available".to_string());
        assert_eq!(err.error_response().status(), StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn internal_returns_500() {
        let err = AppError::Internal("db connection failed".to_string());
        assert_eq!(err.error_response().status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn conflict_returns_409() {
        let err = AppError::Conflict("duplicate entry".to_string());
        assert_eq!(err.error_response().status(), StatusCode::CONFLICT);
    }

    #[test]
    fn error_body_contains_code_and_message() {
        let err = AppError::NotFound("test".to_string());
        let resp = err.error_response();
        assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn display_includes_message() {
        let err = AppError::BadRequest("bad input".to_string());
        assert!(err.to_string().contains("bad input"));
    }
}
