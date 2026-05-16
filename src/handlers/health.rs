use actix_web::{get, web, HttpResponse};
use serde_json::json;
use std::sync::atomic::Ordering;

use crate::AppState;

#[utoipa::path(
    get,
    path = "/health",
    responses(
        (status = 200, description = "Service is healthy"),
        (status = 503, description = "Service degraded — DB unreachable")
    ),
    tag = "Health"
)]
#[get("/health")]
pub async fn health_check(state: web::Data<AppState>) -> HttpResponse {
    let db_status = match state.db.ping().await {
        Ok(_) => "ok",
        Err(_) => "error",
    };

    let sqs_disaster_status = match &state.sqs_disaster_healthy {
        Some(flag) => {
            if flag.load(Ordering::Relaxed) { "ok" } else { "error" }
        }
        None => "disabled",
    };

    let sqs_status_status = match &state.sqs_status_healthy {
        Some(flag) => {
            if flag.load(Ordering::Relaxed) { "ok" } else { "error" }
        }
        None => "disabled",
    };

    let overall = if db_status == "ok" { "ok" } else { "degraded" };
    let status_code = if db_status == "ok" {
        actix_web::http::StatusCode::OK
    } else {
        actix_web::http::StatusCode::SERVICE_UNAVAILABLE
    };

    HttpResponse::build(status_code).json(json!({
        "status": overall,
        "service": "VolunteerMatch Service",
        "version": "1.0.0",
        "components": {
            "database": db_status,
            "sqs_disaster_consumer": sqs_disaster_status,
            "sqs_status_consumer": sqs_status_status
        }
    }))
}
