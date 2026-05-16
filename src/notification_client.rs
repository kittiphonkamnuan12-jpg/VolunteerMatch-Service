use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tracing::{info, warn, error};

use crate::errors::AppError;

#[derive(Debug, Serialize)]
pub struct Location {
    pub lat: f64,
    pub lng: f64,
}

#[derive(Debug, Serialize)]
pub struct VolunteerInfo {
    pub id: String,
    pub name: String,
    pub email: Option<String>,
    pub phone: String,
}

#[derive(Debug, Serialize)]
pub struct VictimInfo {
    pub email: Option<String>,
    pub phone: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct NotificationPayload {
    pub match_id: String,
    pub task_id: String,
    pub task_title: Option<String>,
    pub incident_id: Option<String>,
    pub incident_type: String,
    pub status: String,
    pub urgency: Option<String>,
    pub volunteers_needed: Option<i32>,
    pub location_id: Option<String>,
    pub location: Location,
    pub volunteer: VolunteerInfo,
    pub victim: VictimInfo,
}

#[derive(Debug, Deserialize)]
pub struct NotificationResponse {
    pub message: Option<String>,
    pub notification_id: Option<String>,
    pub status: Option<String>,
}

// ── Circuit Breaker ───────────────────────────────────────────────────────────

#[derive(Debug)]
enum CircuitState {
    /// Normal — requests pass through, tracking consecutive failures
    Closed { failures: u32 },
    /// Tripped — fail fast until reset_timeout elapses
    Open { since: Instant },
    /// One probe allowed to test if downstream recovered
    HalfOpen,
}

struct CircuitBreaker {
    state: CircuitState,
    failure_threshold: u32,
    reset_timeout: Duration,
}

impl CircuitBreaker {
    fn new(failure_threshold: u32, reset_timeout: Duration) -> Self {
        Self {
            state: CircuitState::Closed { failures: 0 },
            failure_threshold,
            reset_timeout,
        }
    }

    /// Returns true if a request should be allowed through.
    /// Transitions Open → HalfOpen when reset_timeout elapses.
    fn is_allowed(&mut self) -> bool {
        if let CircuitState::Open { since } = &self.state {
            if since.elapsed() >= self.reset_timeout {
                info!("[CIRCUIT] reset timeout elapsed — transitioning to half-open");
                self.state = CircuitState::HalfOpen;
                crate::metrics::CIRCUIT_BREAKER_STATE.set(1);
            }
        }
        !matches!(self.state, CircuitState::Open { .. })
    }

    fn on_success(&mut self) {
        if !matches!(self.state, CircuitState::Closed { failures: 0 }) {
            info!("[CIRCUIT] notification circuit closed — downstream recovered");
        }
        self.state = CircuitState::Closed { failures: 0 };
        crate::metrics::CIRCUIT_BREAKER_STATE.set(0);
    }

    fn on_failure(&mut self) {
        let should_open = match &mut self.state {
            CircuitState::Closed { failures } => {
                *failures += 1;
                *failures >= self.failure_threshold
            }
            CircuitState::HalfOpen => true,
            CircuitState::Open { .. } => false,
        };
        if should_open {
            let reason = if matches!(self.state, CircuitState::HalfOpen) {
                "half-open probe failed".to_string()
            } else if let CircuitState::Closed { failures } = &self.state {
                format!("{} consecutive failures", failures)
            } else {
                String::new()
            };
            warn!("[CIRCUIT] notification circuit OPEN — {}", reason);
            self.state = CircuitState::Open { since: Instant::now() };
            crate::metrics::CIRCUIT_BREAKER_STATE.set(2);
        }
    }
}

// ── NotificationClient ────────────────────────────────────────────────────────

pub struct NotificationClient {
    client: Client,
    base_url: String,
    /// Mutex is held only briefly (no await while locked) so std::sync is fine.
    circuit: Mutex<CircuitBreaker>,
}

impl NotificationClient {
    pub fn new(base_url: Option<String>) -> Self {
        let base_url = base_url.unwrap_or_else(|| {
            "https://vk8ohzpki6.execute-api.us-east-1.amazonaws.com/api".to_string()
        });

        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .expect("Failed to create HTTP client");

        Self {
            client,
            base_url,
            circuit: Mutex::new(CircuitBreaker::new(5, Duration::from_secs(30))),
        }
    }

    pub async fn send_notification(
        &self,
        payload: &NotificationPayload,
    ) -> Result<NotificationResponse, AppError> {
        // ── Circuit check (no await, lock released immediately) ───────────────
        {
            let mut cb = self.circuit.lock().unwrap();
            if !cb.is_allowed() {
                warn!(
                    "[CIRCUIT] notification circuit OPEN — skipping match_id={}",
                    payload.match_id
                );
                return Err(AppError::Internal("notification circuit open".to_string()));
            }
        }

        let url = format!("{}/v1/events/volunteer-match", self.base_url);

        info!(
            "[NOTIFICATION] sending | match_id={} volunteer={} victim={:?}",
            payload.match_id, payload.volunteer.id, payload.victim.email
        );

        // ── Retry loop: up to 3 attempts, exponential backoff, transient only ─
        const MAX_ATTEMPTS: u32 = 3;
        let mut attempt = 0u32;

        loop {
            attempt += 1;
            let result = self.client
                .post(&url)
                .header("Content-Type", "application/json")
                .json(payload)
                .send()
                .await;

            match result {
                Err(e) => {
                    // Network / timeout error — transient, retry
                    if attempt < MAX_ATTEMPTS {
                        let delay = retry_delay(attempt);
                        warn!(
                            "[NOTIFICATION] attempt {}/{} failed (retry in {}ms): {}",
                            attempt, MAX_ATTEMPTS, delay.as_millis(), e
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    error!("[NOTIFICATION] all {} attempts failed: {}", MAX_ATTEMPTS, e);
                    self.circuit.lock().unwrap().on_failure();
                    return Err(AppError::Internal(format!("Notification service error: {}", e)));
                }
                Ok(response) if response.status().is_success() => {
                    let body: NotificationResponse = response.json().await.unwrap_or(NotificationResponse {
                        message: None,
                        notification_id: None,
                        status: None,
                    });
                    if attempt > 1 {
                        info!("[NOTIFICATION] sent successfully on attempt {} | match_id={}", attempt, payload.match_id);
                    } else {
                        info!("[NOTIFICATION] sent successfully | match_id={}", payload.match_id);
                    }
                    self.circuit.lock().unwrap().on_success();
                    return Ok(body);
                }
                Ok(response) => {
                    let status = response.status();
                    let error_text = response.text().await.unwrap_or_default();
                    // 5xx = transient (server error), retry; 4xx = permanent, don't retry
                    if status.is_server_error() && attempt < MAX_ATTEMPTS {
                        let delay = retry_delay(attempt);
                        warn!(
                            "[NOTIFICATION] attempt {}/{} got {} (retry in {}ms)",
                            attempt, MAX_ATTEMPTS, status, delay.as_millis()
                        );
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    error!("[NOTIFICATION] failed | status={} error={}", status, error_text);
                    self.circuit.lock().unwrap().on_failure();
                    return Err(AppError::Internal(format!(
                        "Notification service returned {}: {}",
                        status, error_text
                    )));
                }
            }
        }
    }
}

/// Retry delay: 500ms → 1s → 2s with ±25% jitter (attempt is 1-based).
fn retry_delay(attempt: u32) -> Duration {
    use std::time::{SystemTime, UNIX_EPOCH};
    let base_ms: u64 = 500 * (1u64 << (attempt - 1)); // 500, 1000, 2000
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let window = base_ms / 4;
    let offset = (nanos as u64 % (window * 2 + 1)) as i64 - window as i64;
    let ms = (base_ms as i64 + offset).max(100) as u64;
    Duration::from_millis(ms)
}

// ── Unit tests (CircuitBreaker only — no HTTP mocking needed) ─────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circuit_starts_closed_and_allows_requests() {
        let mut cb = CircuitBreaker::new(3, Duration::from_secs(30));
        assert!(cb.is_allowed());
    }

    #[test]
    fn circuit_opens_after_failure_threshold() {
        let mut cb = CircuitBreaker::new(3, Duration::from_secs(30));
        cb.on_failure();
        cb.on_failure();
        assert!(cb.is_allowed()); // still closed at 2
        cb.on_failure();
        assert!(!cb.is_allowed()); // open at 3
    }

    #[test]
    fn circuit_transitions_to_half_open_after_timeout() {
        let mut cb = CircuitBreaker::new(1, Duration::from_millis(10));
        cb.on_failure();
        assert!(!cb.is_allowed()); // open
        std::thread::sleep(Duration::from_millis(20));
        assert!(cb.is_allowed()); // half-open
        assert!(matches!(cb.state, CircuitState::HalfOpen));
    }

    #[test]
    fn circuit_closes_on_success_from_half_open() {
        let mut cb = CircuitBreaker::new(1, Duration::from_millis(10));
        cb.on_failure();
        std::thread::sleep(Duration::from_millis(20));
        cb.is_allowed(); // trigger transition to HalfOpen
        cb.on_success();
        assert!(cb.is_allowed());
        assert!(matches!(cb.state, CircuitState::Closed { failures: 0 }));
    }

    #[test]
    fn circuit_reopens_when_half_open_probe_fails() {
        let mut cb = CircuitBreaker::new(1, Duration::from_millis(10));
        cb.on_failure();
        std::thread::sleep(Duration::from_millis(20));
        cb.is_allowed(); // → HalfOpen
        cb.on_failure(); // probe failed
        assert!(!cb.is_allowed()); // back to Open
    }

    #[test]
    fn success_resets_failure_counter() {
        let mut cb = CircuitBreaker::new(3, Duration::from_secs(30));
        cb.on_failure();
        cb.on_failure();
        cb.on_success(); // reset
        cb.on_failure(); // starts fresh
        assert!(cb.is_allowed()); // still closed (only 1 failure after reset)
    }
}
