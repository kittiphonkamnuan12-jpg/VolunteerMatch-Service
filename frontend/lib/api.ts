const API_BASE = process.env.NEXT_PUBLIC_API_URL ?? "http://localhost:8080/v1";

// ── Types ──────────────────────────────────────────────────────────────────

export interface Volunteer {
  volunteer_id: string;
  name: string;
  phone: string;
  email?: string;
  skills: string[];
  area: string;
  availability: "available" | "busy";
  last_lat?: number;
  last_lng?: number;
  location_updated_at?: string;
  created_at: string;
}

export interface Match {
  match_id: string;
  request_id: string;
  volunteer_id: string;
  status: "pending" | "accepted" | "declined" | "completed";
  matched_at: string;
  incident_id?: string;
  incident_type?: string;
  required_skills?: string[];
}

export interface MatchResponse {
  match_id: string;
  volunteer_id: string;
  required_skills: string[];
  status: string;
  matched_at: string;
  note?: string;
}

export interface RegisterVolunteerRequest {
  name: string;
  phone: string;
  email?: string;
  skills: string[];
  area: string;
}

export interface MatchRequest {
  request_id: string;
  incident_id?: string;
  incident_type: string;
  task_lat?: number;
  task_lng?: number;
  volunteers_needed: number;
  description?: string;
  requester_email?: string;
  requester_phone?: string;
}

// ── Helpers ────────────────────────────────────────────────────────────────

async function apiFetch<T>(
  path: string,
  init?: RequestInit
): Promise<T> {
  const res = await fetch(`${API_BASE}${path}`, {
    headers: { "Content-Type": "application/json", ...init?.headers },
    ...init,
  });
  if (!res.ok) {
    const text = await res.text().catch(() => res.statusText);
    throw new Error(`${res.status}: ${text}`);
  }
  return res.json() as Promise<T>;
}

// ── Volunteer API ──────────────────────────────────────────────────────────

export const volunteerApi = {
  register(body: RegisterVolunteerRequest) {
    return apiFetch<{ volunteer_id: string; name: string }>("/volunteers", {
      method: "POST",
      body: JSON.stringify(body),
    });
  },

  getProfile(volunteerId: string) {
    return apiFetch<Volunteer>(`/volunteers/${volunteerId}/profile`);
  },

  getLocation(volunteerId: string) {
    return apiFetch<{ volunteer_id: string; lat: number; lng: number; updated_at: string }>(
      `/volunteers/${volunteerId}/location`
    );
  },

  updateLocation(volunteerId: string, lat: number, lng: number) {
    return apiFetch<{ message: string }>(`/volunteers/${volunteerId}/location`, {
      method: "PUT",
      body: JSON.stringify({ lat, lng }),
    });
  },
};

// ── Match API ──────────────────────────────────────────────────────────────

export const matchApi = {
  create(requestId: string, body: MatchRequest) {
    return apiFetch<MatchResponse>(`/tasks/${requestId}/match`, {
      method: "POST",
      body: JSON.stringify(body),
    });
  },

  updateStatus(requestId: string, matchId: string, status: string) {
    return apiFetch<MatchResponse>(
      `/tasks/${requestId}/matches/${matchId}/status`,
      {
        method: "PATCH",
        body: JSON.stringify({ status }),
      }
    );
  },
};
