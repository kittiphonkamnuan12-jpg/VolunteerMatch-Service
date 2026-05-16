use actix_web_prom::PrometheusMetricsBuilder;
use once_cell::sync::Lazy;
use prometheus::{IntCounter, IntGauge, opts, register_int_counter, register_int_gauge};

pub static MATCH_CREATED_TOTAL: Lazy<IntCounter> = Lazy::new(|| {
    register_int_counter!(
        opts!("volunteer_match_matches_created_total", "Total number of matches created")
    )
    .expect("metric: matches_created_total")
});

pub static SQS_CONSUMER_ACTIVE: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        opts!("volunteer_match_sqs_consumers_active", "Number of active SQS consumer loops")
    )
    .expect("metric: sqs_consumers_active")
});

pub static CIRCUIT_BREAKER_STATE: Lazy<IntGauge> = Lazy::new(|| {
    register_int_gauge!(
        opts!(
            "volunteer_match_circuit_breaker_state",
            "Circuit breaker state: 0=closed, 1=half-open, 2=open"
        )
    )
    .expect("metric: circuit_breaker_state")
});

/// Force-register all lazy metrics so they appear in /metrics from startup.
pub fn init() {
    Lazy::force(&MATCH_CREATED_TOTAL);
    Lazy::force(&SQS_CONSUMER_ACTIVE);
    Lazy::force(&CIRCUIT_BREAKER_STATE);
}

/// Build the Prometheus middleware that exposes `/metrics` and collects HTTP metrics.
pub fn build_prometheus() -> actix_web_prom::PrometheusMetrics {
    PrometheusMetricsBuilder::new("api")
        .endpoint("/metrics")
        .build()
        .expect("prometheus metrics")
}
