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
