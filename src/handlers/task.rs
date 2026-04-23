use actix_web::{get, post, web, HttpResponse};
use chrono::Utc;
use uuid::Uuid;
use log::info;

use crate::AppState;
use crate::errors::AppError;
use crate::models::task::{CreateTaskRequest, SearchTasksQuery, Task, TaskSummary};

#[utoipa::path(
    post,
    path = "/v1/tasks",
    request_body = CreateTaskRequest,
    responses(
        (status = 201, description = "Task created"),
        (status = 400, description = "Invalid request"),
        (status = 404, description = "Incident not found")
    ),
    tag = "Tasks"
)]
#[post("/tasks")]
pub async fn create_task(
    state: web::Data<AppState>,
    body: web::Json<CreateTaskRequest>,
) -> Result<HttpResponse, AppError> {
    let req = body.into_inner();

    if req.title.trim().is_empty()
        || req.incident_id.trim().is_empty()
        || req.volunteers_needed <= 0
    {
        return Err(AppError::BadRequest(
            "missing or invalid required fields: incident_id, title, volunteers_needed".to_string(),
        ));
    }

    // ── ตรวจสอบ incident + auto-derive fields ────────────────────────────────
    let (urgency, location_id, required_skills, task_lat, task_lng) =
        match state.incident_client.get_incident(&req.incident_id).await? {
            Some(incident) => {
                info!(
                    "[TASK] incident {} — type={} severity={} status={} gps={:?},{:?}",
                    incident.incident_id, incident.incident_type, incident.severity, incident.status,
                    incident.lat, incident.lng
                );
                let urgency = req.urgency.clone().unwrap_or_else(|| incident.to_urgency());
                let location_id = req.location_id.clone().unwrap_or_else(|| incident.to_location_id());
                let skills = req.required_skills.clone().unwrap_or_else(|| incident.to_required_skills());
                // GPS: prefer request override, then incident coords
                let lat = req.lat.or(incident.lat);
                let lng = req.lng.or(incident.lng);
                (urgency, location_id, skills, lat, lng)
            }
            None => {
                // INCIDENT_SERVICE_URL ไม่ได้ config — ต้องส่งครบเอง
                let urgency = req.urgency.clone().ok_or_else(|| {
                    AppError::BadRequest("urgency is required when INCIDENT_SERVICE_URL is not configured".to_string())
                })?;
                let location_id = req.location_id.clone().ok_or_else(|| {
                    AppError::BadRequest("location_id is required when INCIDENT_SERVICE_URL is not configured".to_string())
                })?;
                let skills = req.required_skills.clone().ok_or_else(|| {
                    AppError::BadRequest("required_skills is required when INCIDENT_SERVICE_URL is not configured".to_string())
                })?;
                (urgency, location_id, skills, req.lat, req.lng)
            }
        };

    if required_skills.is_empty() {
        return Err(AppError::BadRequest("required_skills must not be empty".to_string()));
    }

    let valid_urgency = ["low", "medium", "high", "critical"];
    if !valid_urgency.contains(&urgency.as_str()) {
        return Err(AppError::BadRequest(
            "urgency must be one of: low, medium, high, critical".to_string(),
        ));
    }

    let task = Task {
        task_id: format!("TASK-{}", &Uuid::new_v4().to_string()[..8].to_uppercase()),
        incident_id: req.incident_id,
        title: req.title,
        required_skills,
        location_id,
        task_lat,
        task_lng,
        volunteers_needed: req.volunteers_needed,
        volunteers_matched: 0,
        urgency,
        status: "open".to_string(),
        created_at: Utc::now(),
    };

    state.db.create_task(&task).await?;

    info!("[TASK] created: {}", task.task_id);

    Ok(HttpResponse::Created().json(serde_json::json!({
        "task_id": task.task_id,
        "incident_id": task.incident_id,
        "urgency": task.urgency,
        "status": task.status,
        "task_lat": task.task_lat,
        "task_lng": task.task_lng,
        "created_at": task.created_at,
    })))
}

#[utoipa::path(
    get,
    path = "/v1/tasks",
    params(
        ("location_id" = Option<String>, Query, description = "Filter by location"),
        ("required_skills" = Option<String>, Query, description = "Filter by skill"),
        ("status" = Option<String>, Query, description = "Filter by status (default: open)")
    ),
    responses(
        (status = 200, description = "List of tasks", body = Vec<TaskSummary>),
        (status = 400, description = "Invalid status value")
    ),
    tag = "Tasks"
)]
#[get("/tasks")]
pub async fn search_tasks(
    state: web::Data<AppState>,
    query: web::Query<SearchTasksQuery>,
) -> Result<HttpResponse, AppError> {
    let status = query.status.as_deref().unwrap_or("open");

    let valid_statuses = ["open", "partially_filled", "filled", "completed", "cancelled"];
    if !valid_statuses.contains(&status) {
        return Err(AppError::BadRequest("invalid status value".to_string()));
    }

    let tasks = state
        .db
        .list_tasks(
            query.location_id.as_deref(),
            query.required_skills.as_deref(),
            status,
        )
        .await?;

    let summaries: Vec<TaskSummary> = tasks
        .into_iter()
        .map(|t| TaskSummary {
            task_id: t.task_id,
            title: t.title,
            urgency: t.urgency,
            required_skills: t.required_skills,
            location_id: t.location_id,
            task_lat: t.task_lat,
            task_lng: t.task_lng,
            volunteers_needed: t.volunteers_needed,
            volunteers_matched: t.volunteers_matched,
            status: t.status,
        })
        .collect();

    Ok(HttpResponse::Ok().json(summaries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{http::StatusCode, test, App};

    use crate::test_helpers::{make_state, test_task, MockDb};

    #[actix_web::test]
    async fn create_task_empty_title_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(create_task),
        )
        .await;

        let body = serde_json::json!({
            "incident_id": "INC-001",
            "title": "",
            "required_skills": ["driving"],
            "location_id": "BKK",
            "volunteers_needed": 2,
            "urgency": "high"
        });
        let req = test::TestRequest::post()
            .uri("/tasks")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn create_task_invalid_urgency_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(create_task),
        )
        .await;

        let body = serde_json::json!({
            "incident_id": "INC-001",
            "title": "Test Task",
            "required_skills": ["driving"],
            "location_id": "BKK",
            "volunteers_needed": 2,
            "urgency": "extreme"  // ไม่ใช่ low/medium/high/critical
        });
        let req = test::TestRequest::post()
            .uri("/tasks")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn create_task_zero_volunteers_needed_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(create_task),
        )
        .await;

        let body = serde_json::json!({
            "incident_id": "INC-001",
            "title": "Test Task",
            "required_skills": ["driving"],
            "location_id": "BKK",
            "volunteers_needed": 0,
            "urgency": "high"
        });
        let req = test::TestRequest::post()
            .uri("/tasks")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn create_task_empty_skills_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(create_task),
        )
        .await;

        let body = serde_json::json!({
            "incident_id": "INC-001",
            "title": "Test Task",
            "required_skills": [],
            "location_id": "BKK",
            "volunteers_needed": 2,
            "urgency": "high"
        });
        let req = test::TestRequest::post()
            .uri("/tasks")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn create_task_valid_returns_201_with_task_id() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(create_task),
        )
        .await;

        let body = serde_json::json!({
            "incident_id": "INC-001",
            "title": "ช่วยเหลือผู้ประสบภัย",
            "required_skills": ["driving"],
            "location_id": "BKK",
            "volunteers_needed": 3,
            "urgency": "critical"
        });
        let req = test::TestRequest::post()
            .uri("/tasks")
            .set_json(&body)
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::CREATED);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body["task_id"].as_str().unwrap().starts_with("TASK-"));
        assert_eq!(body["status"], "open");
    }

    #[actix_web::test]
    async fn search_tasks_invalid_status_returns_400() {
        let app = test::init_service(
            App::new()
                .app_data(make_state(MockDb::new()))
                .service(search_tasks),
        )
        .await;

        let req = test::TestRequest::get()
            .uri("/tasks?status=invalid_status")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[actix_web::test]
    async fn search_tasks_default_returns_200_list() {
        let db = MockDb::new()
            .with_task(test_task("TASK-00000001"))
            .with_task(test_task("TASK-00000002"));
        let app = test::init_service(
            App::new()
                .app_data(make_state(db))
                .service(search_tasks),
        )
        .await;

        let req = test::TestRequest::get().uri("/tasks").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), StatusCode::OK);

        let body: serde_json::Value = test::read_body_json(resp).await;
        assert!(body.as_array().unwrap().len() >= 2);
    }

    #[actix_web::test]
    async fn search_tasks_all_urgency_values_accepted() {
        for urgency in &["low", "medium", "high", "critical"] {
            let mut task = test_task("TASK-URGENCY01");
            task.urgency = urgency.to_string();
            let db = MockDb::new().with_task(task);
            let app = test::init_service(
                App::new()
                    .app_data(make_state(db))
                    .service(search_tasks),
            )
            .await;

            let req = test::TestRequest::get().uri("/tasks").to_request();
            let resp = test::call_service(&app, req).await;
            assert_eq!(resp.status(), StatusCode::OK);
        }
    }
}
