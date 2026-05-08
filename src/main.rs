use actix_web::{middleware, web, App, HttpServer};
use actix_web::middleware::from_fn;
use actix_cors::Cors;
use aws_config::BehaviorVersion;
use aws_config::timeout::TimeoutConfig;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use std::time::Duration;
use dotenv::dotenv;
use log::info;
use uuid::Uuid;
use utoipa::OpenApi;
use utoipa_swagger_ui::SwaggerUi;

mod db;
mod errors;
mod handlers;
mod messaging;
mod models;
mod notification_client;
mod sqs_consumer;
mod sqs_status_consumer;

use db::{Db, DbRepository};
use messaging::{Messenger, MessengerTrait};
use notification_client::NotificationClient;

pub struct AppState {
    pub db: Arc<dyn DbRepository>,
    pub messenger: Arc<dyn MessengerTrait>,
    pub notification_client: Arc<NotificationClient>,
}

#[cfg(test)]
mod test_helpers;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "VolunteerMatch Service",
        version = "1.0.0",
        description = "Microservice สำหรับจับคู่อาสาสมัครกับงานในระบบตอบสนองภัยพิบัติ"
    ),
    paths(
        handlers::health::health_check,
        handlers::volunteer::register_volunteer,
        handlers::volunteer::update_location,
        handlers::volunteer::get_location,
        handlers::volunteer::get_volunteer_profile,
        handlers::match_handler::match_volunteer,
        handlers::match_handler::update_match_status,
    ),
    components(schemas(
        models::volunteer::RegisterVolunteerRequest,
        models::volunteer::RegisterVolunteerResponse,
        models::volunteer::UpdateLocationRequest,
        models::volunteer::LocationResponse,
        models::volunteer::VolunteerProfile,
        models::match_model::MatchRequest,
        models::match_model::MatchResponse,
        models::match_model::UpdateMatchStatusRequest,

    )),
    tags(
        (name = "Health", description = "Health check"),
        (name = "Volunteers", description = "ลงทะเบียนและติดตาม GPS อาสาสมัคร"),
        (name = "Matches", description = "จับคู่อาสากับงาน"),
    )
)]
struct ApiDoc;

async fn trace_id_middleware(
    req: actix_web::dev::ServiceRequest,
    next: actix_web::middleware::Next<impl actix_web::body::MessageBody>,
) -> Result<actix_web::dev::ServiceResponse<impl actix_web::body::MessageBody>, actix_web::Error> {
    let trace_id = Uuid::new_v4().to_string();
    let mut res = next.call(req).await?;
    res.headers_mut().insert(
        actix_web::http::header::HeaderName::from_static("x-trace-id"),
        actix_web::http::header::HeaderValue::from_str(&trace_id).unwrap(),
    );
    Ok(res)
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    dotenv().ok();
    env_logger::init_from_env(env_logger::Env::default().default_filter_or("info"));

    let database_url = std::env::var("DATABASE_URL")
        .expect("DATABASE_URL must be set");

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&database_url)
        .await
        .expect("Failed to connect to Postgres");

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("Failed to run migrations");

    info!("Database connected and migrations applied");

    let timeout_config = TimeoutConfig::builder()
        .operation_timeout(Duration::from_secs(5))
        .operation_attempt_timeout(Duration::from_secs(5))
        .build();

    let aws_cfg = aws_config::defaults(BehaviorVersion::latest())
        .timeout_config(timeout_config)
        .load()
        .await;

    let sns_client = aws_sdk_sns::Client::new(&aws_cfg);

    let sqs_timeout_config = TimeoutConfig::builder()
        .operation_timeout(Duration::from_secs(30))
        .operation_attempt_timeout(Duration::from_secs(30))
        .build();
    let sqs_aws_cfg = aws_config::defaults(BehaviorVersion::latest())
        .timeout_config(sqs_timeout_config)
        .load()
        .await;
    let db: Arc<dyn DbRepository> = Arc::new(Db::new(pool));
    let messenger: Arc<dyn MessengerTrait> = Arc::new(Messenger::new(sns_client));

    let notification_service_url = std::env::var("NOTIFICATION_SERVICE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty());
    if let Some(ref url) = notification_service_url {
        info!("RightCall Notification Service: {}", url);
    } else {
        info!("NOTIFICATION_SERVICE_URL not set — using default RightCall Service URL");
    }
    let notification_client = Arc::new(NotificationClient::new(notification_service_url));

    let app_state = Arc::new(AppState {
        db: Arc::clone(&db),
        messenger: Arc::clone(&messenger),
        notification_client: Arc::clone(&notification_client),
    });

    // Spawn SQS consumer for new disaster requests
    let sqs_queue_url = std::env::var("SQS_QUEUE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty());
    if let Some(queue_url) = sqs_queue_url {
        let consumer_state = Arc::clone(&app_state);
        let consumer_sqs = aws_sdk_sqs::Client::new(&sqs_aws_cfg);
        let consumer_sns = aws_sdk_sns::Client::new(&sqs_aws_cfg);
        tokio::spawn(async move {
            sqs_consumer::run(consumer_sqs, consumer_sns, queue_url, consumer_state).await;
        });
    } else {
        info!("[SQS] SQS_QUEUE_URL not set — disaster-request consumer disabled");
    }

    // Spawn SQS consumer for volunteer status updates (raw message, no SNS envelope)
    // Queue: arn:aws:sqs:us-east-1:533266968147:update-status-volunteers
    let sqs_status_queue_url = std::env::var("SQS_STATUS_UPDATE_QUEUE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty());
    if let Some(queue_url) = sqs_status_queue_url {
        let consumer_state = Arc::clone(&app_state);
        let consumer_sqs = aws_sdk_sqs::Client::new(&sqs_aws_cfg);
        tokio::spawn(async move {
            sqs_status_consumer::run(consumer_sqs, queue_url, consumer_state).await;
        });
    } else {
        info!("[STATUS-SQS] SQS_STATUS_UPDATE_QUEUE_URL not set — status-update consumer disabled");
    }

    let host = std::env::var("HOST").unwrap_or("0.0.0.0".to_string());
    let port: u16 = std::env::var("PORT")
        .unwrap_or("8080".to_string())
        .parse()
        .unwrap_or(8080);

    info!("VolunteerMatch Service starting on {}:{}", host, port);
    info!("Swagger UI: http://{}:{}/swagger-ui/", host, port);

    let openapi = ApiDoc::openapi();

    HttpServer::new(move || {
        let state = web::Data::from(Arc::clone(&app_state));

        App::new()
            .app_data(state)
            .app_data(
                web::JsonConfig::default()
                    .error_handler(|err, _req| {
                        let msg = format!("invalid JSON: {}", err);
                        actix_web::error::InternalError::from_response(
                            err,
                            actix_web::HttpResponse::BadRequest()
                                .json(serde_json::json!({ "error": msg })),
                        )
                        .into()
                    }),
            )
            .wrap(
                Cors::default()
                    .allow_any_origin()
                    .allow_any_method()
                    .allow_any_header()
                    .expose_any_header()
            )
            .wrap(from_fn(trace_id_middleware))
            .wrap(middleware::Logger::default())
            // Swagger UI
            .service(
                SwaggerUi::new("/swagger-ui/{_:.*}")
                    .url("/api-docs/openapi.json", openapi.clone()),
            )
            // API routes
            .service(handlers::health::health_check)
            .service(
                web::scope("/v1")
                    .service(handlers::volunteer::list_volunteers)
                    .service(handlers::volunteer::register_volunteer)
                    .service(handlers::volunteer::update_location)
                    .service(handlers::volunteer::get_location)
                    .service(handlers::volunteer::get_volunteer_profile)
                    .service(handlers::volunteer::update_availability)
                    .service(handlers::volunteer::list_matches)
                    .service(handlers::match_handler::match_volunteer)
                    .service(handlers::match_handler::update_match_status),
            )
    })
    .bind((host, port))?
    .run()
    .await
}
