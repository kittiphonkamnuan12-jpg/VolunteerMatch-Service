use chrono::Utc;
use tracing::{error, info, warn};
use std::sync::Arc;
use uuid::Uuid;

use crate::AppState;
use crate::models::match_model::{Match, skills_for_incident_type};
use crate::models::volunteer::Volunteer;
use crate::notification_client::{Location, NotificationPayload, VictimInfo, VolunteerInfo};

// ── Constants ────────────────────────────────────────────────────────────────

pub const DEFAULT_COORDS: (f64, f64) = (13.7563, 100.5018); // Bangkok fallback
pub const RADIUS_STEPS_KM: &[f64] = &[50.0, 100.0, 200.0];
pub const MAX_REMATCH_RADIUS_KM: f64 = 300.0;
pub const KNOWN_INCIDENT_TYPES: &[&str] = &["FLOOD", "FIRE", "EARTHQUAKE"];

/// Thailand geographic bounds for GPS validation
pub const THAILAND_LAT_RANGE: std::ops::RangeInclusive<f64> = 5.5..=20.5;
pub const THAILAND_LNG_RANGE: std::ops::RangeInclusive<f64> = 97.5..=105.7;

// ── Enums ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchStatus {
    Pending,
    Accepted,
    Declined,
    Completed,
}

impl MatchStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            MatchStatus::Pending => "pending",
            MatchStatus::Accepted => "accepted",
            MatchStatus::Declined => "declined",
            MatchStatus::Completed => "completed",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(MatchStatus::Pending),
            "accepted" => Some(MatchStatus::Accepted),
            "declined" => Some(MatchStatus::Declined),
            "completed" => Some(MatchStatus::Completed),
            _ => None,
        }
    }

    pub fn can_transition_to(&self, next: &MatchStatus) -> bool {
        matches!(
            (self, next),
            (MatchStatus::Pending, MatchStatus::Accepted)
                | (MatchStatus::Pending, MatchStatus::Declined)
                | (MatchStatus::Accepted, MatchStatus::Completed)
                | (MatchStatus::Accepted, MatchStatus::Declined)
        )
    }

    pub fn releases_volunteer(&self) -> bool {
        matches!(self, MatchStatus::Declined | MatchStatus::Completed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Available,
    Busy,
}

impl Availability {
    pub fn as_str(&self) -> &'static str {
        match self {
            Availability::Available => "available",
            Availability::Busy => "busy",
        }
    }
}

// ── Geo helpers ───────────────────────────────────────────────────────────────

pub fn haversine_km(lat1: f64, lng1: f64, lat2: f64, lng2: f64) -> f64 {
    let r = 6371.0_f64;
    let dlat = (lat2 - lat1).to_radians();
    let dlng = (lng2 - lng1).to_radians();
    let a = (dlat / 2.0).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlng / 2.0).sin().powi(2);
    r * 2.0 * a.sqrt().asin()
}

pub fn pick_volunteer_within<'a>(
    candidates: &'a [Volunteer],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
    radius_km: f64,
) -> Option<&'a Volunteer> {
    let (tlat, tlng) = (task_lat?, task_lng?);
    candidates
        .iter()
        .filter_map(|v| {
            let (vlat, vlng) = (v.last_lat?, v.last_lng?);
            let dist = haversine_km(vlat, vlng, tlat, tlng);
            if dist <= radius_km { Some((v, dist)) } else { None }
        })
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap())
        .map(|(v, _)| v)
}

/// ลอง radius steps (50→100→200km) แล้ว unlimited หรือถ้ามี cap_km จะหยุดที่ cap นั้น
pub fn pick_volunteer_with_expansion<'a>(
    candidates: &'a [Volunteer],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
    cap_km: Option<f64>,
) -> Option<(&'a Volunteer, String)> {
    for &radius in RADIUS_STEPS_KM {
        if let Some(v) = pick_volunteer_within(candidates, task_lat, task_lng, radius) {
            let note = if radius > RADIUS_STEPS_KM[0] {
                format!("matched with expanded radius {}km", radius)
            } else {
                String::new()
            };
            return Some((v, note));
        }
    }
    if task_lat.is_some() && task_lng.is_some() {
        match cap_km {
            Some(cap) => pick_volunteer_within(candidates, task_lat, task_lng, cap)
                .map(|v| (v, format!("matched within {}km cap", cap))),
            None => candidates
                .iter()
                .find(|v| v.last_lat.is_some() && v.last_lng.is_some())
                .map(|v| (v, "matched with no radius limit".to_string())),
        }
    } else if cap_km.is_none() {
        candidates
            .first()
            .map(|v| (v, "matched without GPS (no coordinates available)".to_string()))
    } else {
        None
    }
}

/// skill fallback: คืน skill subsets ที่ลดหลั่นลง
pub fn skill_fallbacks(full_skills: &[String]) -> Vec<Vec<String>> {
    let mut result = vec![full_skills.to_vec()];
    for i in 1..full_skills.len() {
        result.push(full_skills[i..].to_vec());
    }
    let fallback = vec!["first_aid".to_string()];
    if !result.contains(&fallback) {
        result.push(fallback);
    }
    result
}

pub fn resolve_coords(
    task_lat: Option<f64>,
    task_lng: Option<f64>,
    vol_lat: Option<f64>,
    vol_lng: Option<f64>,
) -> (f64, f64) {
    match (task_lat, task_lng) {
        (Some(a), Some(b)) => (a, b),
        _ => match (vol_lat, vol_lng) {
            (Some(a), Some(b)) => (a, b),
            _ => DEFAULT_COORDS,
        },
    }
}

// ── Match construction ───────────────────────────────────────────────────────

pub fn generate_match_id() -> String {
    format!("MATCH-{}", &Uuid::new_v4().to_string()[..8].to_uppercase())
}

pub struct NewMatchParams<'a> {
    pub request_id: &'a str,
    pub volunteer_id: &'a str,
    pub incident_id: Option<String>,
    pub incident_type: &'a str,
    pub requester_email: Option<String>,
    pub requester_phone: Option<String>,
    pub volunteers_needed: i32,
    pub task_lat: Option<f64>,
    pub task_lng: Option<f64>,
}

pub fn build_new_match(params: &NewMatchParams) -> Match {
    Match {
        match_id: generate_match_id(),
        request_id: params.request_id.to_string(),
        volunteer_id: params.volunteer_id.to_string(),
        status: MatchStatus::Pending.as_str().to_string(),
        matched_at: Utc::now(),
        incident_id: params.incident_id.clone(),
        incident_type: Some(params.incident_type.to_string()),
        requester_email: params.requester_email.clone(),
        requester_phone: params.requester_phone.clone(),
        volunteers_needed: params.volunteers_needed,
        task_lat: params.task_lat,
        task_lng: params.task_lng,
    }
}

// ── Notification context ─────────────────────────────────────────────────────

pub struct NotifyContext {
    pub match_id: String,
    pub request_id: String,
    pub task_title: Option<String>,
    pub incident_id: Option<String>,
    pub incident_type: String,
    pub status: MatchStatus,
    pub urgency: Option<String>,
    pub volunteers_needed: Option<i32>,
    pub requester_email: Option<String>,
    pub requester_phone: Option<String>,
    pub task_lat: Option<f64>,
    pub task_lng: Option<f64>,
}

// ── Async spawn helpers ──────────────────────────────────────────────────────

pub fn spawn_sns_status(
    state: &Arc<AppState>,
    match_id: &str,
    request_id: &str,
    volunteer_id: &str,
    incident_id: Option<&str>,
    status: MatchStatus,
) {
    let messenger = state.messenger.clone();
    let mid = match_id.to_string();
    let rid = request_id.to_string();
    let vid = volunteer_id.to_string();
    let iid = incident_id.map(str::to_string);
    let sc = status.as_str().to_string();
    tokio::spawn(async move {
        if let Err(e) = messenger
            .publish_match_status_changed(&mid, &rid, &vid, iid.as_deref(), &sc)
            .await
        {
            error!("[SNS] publish {} failed: {}", sc, e);
        }
    });
}

pub fn spawn_sns_exhausted(state: &Arc<AppState>, request_id: &str, incident_id: Option<&str>) {
    let messenger = state.messenger.clone();
    let rid = request_id.to_string();
    let iid = incident_id.map(str::to_string);
    tokio::spawn(async move {
        if let Err(e) = messenger
            .publish_match_exhausted(&rid, iid.as_deref(), "no_available_volunteers")
            .await
        {
            error!("[SNS] publish exhausted failed: {}", e);
        }
    });
}

pub fn spawn_notification(state: &Arc<AppState>, ctx: &NotifyContext, volunteer: &Volunteer) {
    let nc = state.notification_client.clone();
    let (lat, lng) = resolve_coords(ctx.task_lat, ctx.task_lng, volunteer.last_lat, volunteer.last_lng);
    let payload = NotificationPayload {
        match_id: ctx.match_id.clone(),
        task_id: ctx.request_id.clone(),
        task_title: ctx.task_title.clone(),
        incident_id: ctx.incident_id.clone(),
        incident_type: ctx.incident_type.clone(),
        status: ctx.status.as_str().to_string(),
        urgency: ctx.urgency.clone(),
        volunteers_needed: ctx.volunteers_needed,
        location_id: Some(volunteer.area.clone()),
        location: Location { lat, lng },
        volunteer: VolunteerInfo {
            id: volunteer.volunteer_id.clone(),
            name: volunteer.name.clone(),
            email: volunteer.email.clone(),
            phone: volunteer.phone.clone(),
        },
        victim: VictimInfo {
            email: ctx.requester_email.clone(),
            phone: ctx.requester_phone.clone(),
        },
    };
    tokio::spawn(async move {
        if let Err(e) = nc.send_notification(&payload).await {
            error!("[Notification] RightCall failed: {}", e);
        }
    });
}

// ── Shared rematch logic ──────────────────────────────────────────────────────

pub struct RematchContext {
    pub request_id: String,
    pub incident_type: String,
    pub incident_id: Option<String>,
    pub requester_email: Option<String>,
    pub requester_phone: Option<String>,
    pub volunteers_needed: i32,
    pub task_lat: Option<f64>,
    pub task_lng: Option<f64>,
    pub orig_match_id: String,
    pub orig_vol_id: String,
}

pub async fn run_rematch(state: Arc<AppState>, ctx: RematchContext) {
    let active_count = match state.db.count_active_matches_for_request(&ctx.request_id).await {
        Ok(n) => n,
        Err(e) => {
            error!("[REMATCH] count_active_matches failed: {}", e);
            return;
        }
    };

    if active_count >= ctx.volunteers_needed as i64 {
        info!(
            "[REMATCH] request_id={} already fully matched ({}/{}), no rematch needed",
            ctx.request_id, active_count, ctx.volunteers_needed
        );
        return;
    }

    let still_needed = ctx.volunteers_needed as i64 - active_count;

    let mut exclude_ids = match build_exclude_ids(&state, &ctx.request_id).await {
        Some(ids) => ids,
        None => return,
    };

    let required_skills = skills_for_incident_type(&ctx.incident_type);
    let skill_sets = skill_fallbacks(&required_skills);
    let mut newly_matched = 0i32;

    for _ in 0..still_needed {
        let volunteer = match find_next_volunteer(&state, &skill_sets, &exclude_ids, ctx.task_lat, ctx.task_lng).await {
            Some(v) => v,
            None => break,
        };

        let new_match = build_new_match(&NewMatchParams {
            request_id: &ctx.request_id,
            volunteer_id: &volunteer.volunteer_id,
            incident_id: ctx.incident_id.clone(),
            incident_type: &ctx.incident_type,
            requester_email: ctx.requester_email.clone(),
            requester_phone: ctx.requester_phone.clone(),
            volunteers_needed: ctx.volunteers_needed,
            task_lat: ctx.task_lat,
            task_lng: ctx.task_lng,
        });

        if let Err(e) = state.db.create_match(&new_match).await {
            error!("[REMATCH] create_match failed: {}", e);
            return;
        }
        crate::metrics::MATCH_CREATED_TOTAL.inc();
        // Saga compensation: if marking volunteer busy fails, roll back the match
        // to prevent a zombie match (pending match with still-available volunteer).
        if let Err(e) = state.db.update_volunteer_availability(&volunteer.volunteer_id, Availability::Busy.as_str()).await {
            error!("[REMATCH] update_availability failed — rolling back match {}: {}", new_match.match_id, e);
            if let Err(rb) = state.db.update_match_status(&new_match.match_id, "failed").await {
                error!("[REMATCH] rollback update_match_status also failed: {}", rb);
            }
            return;
        }

        exclude_ids.push(volunteer.volunteer_id.clone());
        newly_matched += 1;

        spawn_sns_status(&state, &new_match.match_id, &ctx.request_id, &volunteer.volunteer_id, ctx.incident_id.as_deref(), MatchStatus::Pending);

        let notify = NotifyContext {
            match_id: new_match.match_id.clone(),
            request_id: ctx.request_id.clone(),
            task_title: None,
            incident_id: ctx.incident_id.clone(),
            incident_type: ctx.incident_type.clone(),
            status: MatchStatus::Pending,
            urgency: None,
            volunteers_needed: Some(ctx.volunteers_needed),
            requester_email: ctx.requester_email.clone(),
            requester_phone: ctx.requester_phone.clone(),
            task_lat: ctx.task_lat,
            task_lng: ctx.task_lng,
        };
        spawn_notification(&state, &notify, &volunteer);

        info!(
            "[REMATCH] request_id={} → new match {} volunteer={}",
            ctx.request_id, new_match.match_id, volunteer.volunteer_id
        );
    }

    if newly_matched == 0 {
        warn!(
            "[REMATCH] request_id={} — no volunteers within {}km, exhausted",
            ctx.request_id, MAX_REMATCH_RADIUS_KM
        );
        spawn_sns_status(&state, &ctx.orig_match_id, &ctx.request_id, &ctx.orig_vol_id, ctx.incident_id.as_deref(), MatchStatus::Declined);
        spawn_sns_exhausted(&state, &ctx.request_id, ctx.incident_id.as_deref());
    }
}

// ── Private helpers ───────────────────────────────────────────────────────────

async fn build_exclude_ids(state: &Arc<AppState>, request_id: &str) -> Option<Vec<String>> {
    let declined = match state.db.find_declined_volunteer_ids(request_id).await {
        Ok(ids) => ids,
        Err(e) => { error!("[REMATCH] find_declined_ids failed: {}", e); return None; }
    };
    let active = match state.db.find_active_volunteer_ids_for_request(request_id).await {
        Ok(ids) => ids,
        Err(e) => { error!("[REMATCH] find_active_ids failed: {}", e); return None; }
    };
    Some(declined.into_iter().chain(active).collect())
}

async fn find_next_volunteer(
    state: &Arc<AppState>,
    skill_sets: &[Vec<String>],
    exclude_ids: &[String],
    task_lat: Option<f64>,
    task_lng: Option<f64>,
) -> Option<Volunteer> {
    for skills in skill_sets {
        let candidates = match state.db.list_available_volunteers_excluding(skills, exclude_ids).await {
            Ok(c) => c,
            Err(e) => { error!("[REMATCH] list_available_volunteers failed: {}", e); return None; }
        };
        if candidates.is_empty() { continue; }
        if let Some((v, _)) = pick_volunteer_with_expansion(&candidates, task_lat, task_lng, Some(MAX_REMATCH_RADIUS_KM)) {
            return Some(v.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_status_transitions() {
        assert!(MatchStatus::Pending.can_transition_to(&MatchStatus::Accepted));
        assert!(MatchStatus::Pending.can_transition_to(&MatchStatus::Declined));
        assert!(MatchStatus::Accepted.can_transition_to(&MatchStatus::Completed));
        assert!(MatchStatus::Accepted.can_transition_to(&MatchStatus::Declined));
        assert!(!MatchStatus::Completed.can_transition_to(&MatchStatus::Accepted));
        assert!(!MatchStatus::Declined.can_transition_to(&MatchStatus::Accepted));
    }

    #[test]
    fn match_status_releases_volunteer() {
        assert!(!MatchStatus::Pending.releases_volunteer());
        assert!(!MatchStatus::Accepted.releases_volunteer());
        assert!(MatchStatus::Declined.releases_volunteer());
        assert!(MatchStatus::Completed.releases_volunteer());
    }

    #[test]
    fn skill_fallbacks_flood() {
        let skills = vec!["boat".to_string(), "rescue".to_string()];
        let sets = skill_fallbacks(&skills);
        assert_eq!(sets[0], vec!["boat", "rescue"]);
        assert_eq!(sets[1], vec!["rescue"]);
        assert!(sets.last().unwrap().contains(&"first_aid".to_string()));
    }

    #[test]
    fn resolve_coords_prefers_task() {
        assert_eq!(resolve_coords(Some(1.0), Some(2.0), Some(3.0), Some(4.0)), (1.0, 2.0));
    }

    #[test]
    fn resolve_coords_fallback_to_volunteer() {
        assert_eq!(resolve_coords(None, None, Some(3.0), Some(4.0)), (3.0, 4.0));
    }

    #[test]
    fn resolve_coords_fallback_to_default() {
        assert_eq!(resolve_coords(None, None, None, None), DEFAULT_COORDS);
    }

    #[test]
    fn generate_match_id_has_correct_format() {
        let id = generate_match_id();
        assert!(id.starts_with("MATCH-"));
        assert_eq!(id.len(), 14); // "MATCH-" (6) + 8 chars
    }
}
