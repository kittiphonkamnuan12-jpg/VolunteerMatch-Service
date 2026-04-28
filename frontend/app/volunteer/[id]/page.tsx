"use client";

import { use, useEffect, useState, useCallback } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Separator } from "@/components/ui/separator";
import { volunteerApi, matchApi, type Volunteer } from "@/lib/api";

interface PendingMatch {
  match_id: string;
  request_id: string;
  incident_type?: string;
  required_skills?: string[];
  matched_at: string;
}

export default function VolunteerAppPage({
  params,
}: {
  params: Promise<{ id: string }>;
}) {
  const { id } = use(params);

  const [volunteer, setVolunteer] = useState<Volunteer | null>(null);
  const [pendingMatch, setPendingMatch] = useState<PendingMatch | null>(null);
  const [loadingProfile, setLoadingProfile] = useState(true);
  const [actionLoading, setActionLoading] = useState<"accept" | "decline" | null>(null);
  const [message, setMessage] = useState<{ type: "success" | "error"; text: string } | null>(null);
  const [lastStatus, setLastStatus] = useState<string | null>(null);

  const loadProfile = useCallback(async () => {
    try {
      const data = await volunteerApi.getProfile(id);
      setVolunteer(data);
    } catch {
      setVolunteer(null);
    } finally {
      setLoadingProfile(false);
    }
  }, [id]);

  useEffect(() => {
    loadProfile();
  }, [loadProfile]);

  // Simulate fetching pending match via URL param (in real use, passed as query)
  useEffect(() => {
    const url = new URL(window.location.href);
    const matchId = url.searchParams.get("match_id");
    const requestId = url.searchParams.get("request_id");
    const incidentType = url.searchParams.get("incident_type");

    if (matchId && requestId) {
      setPendingMatch({
        match_id: matchId,
        request_id: requestId,
        incident_type: incidentType ?? undefined,
        required_skills: [],
        matched_at: new Date().toISOString(),
      });
    }
  }, []);

  async function handleAction(action: "accepted" | "declined") {
    if (!pendingMatch) return;
    setActionLoading(action === "accepted" ? "accept" : "decline");
    setMessage(null);
    try {
      const result = await matchApi.updateStatus(
        pendingMatch.request_id,
        pendingMatch.match_id,
        action
      );
      setLastStatus(result.status);
      setPendingMatch(null);
      setMessage({
        type: "success",
        text:
          action === "accepted"
            ? "รับงานเรียบร้อย! ทีมงานจะติดต่อกลับหาคุณเร็วๆ นี้"
            : "ปฏิเสธงานแล้ว ระบบจะหาอาสาสมัครคนถัดไป",
      });
      await loadProfile();
    } catch (err) {
      setMessage({
        type: "error",
        text: err instanceof Error ? err.message : "เกิดข้อผิดพลาด",
      });
    } finally {
      setActionLoading(null);
    }
  }

  if (loadingProfile) {
    return (
      <div className="mx-auto max-w-lg px-4 py-12">
        <Skeleton className="mb-4 h-8 w-48" />
        <Skeleton className="h-48 w-full rounded-xl" />
      </div>
    );
  }

  if (!volunteer) {
    return (
      <div className="mx-auto max-w-lg px-4 py-12 text-center">
        <p className="text-sm text-muted-foreground">ไม่พบอาสาสมัคร: {id}</p>
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-lg px-4 py-8">
      {/* Header */}
      <div className="mb-2 flex items-center gap-2">
        <span className="text-xl font-semibold">🚨 VolunteerMatch</span>
        <Badge className="bg-blue-500/15 text-blue-400">Volunteer App</Badge>
      </div>
      <p className="mb-6 text-xs text-muted-foreground font-mono">{id}</p>

      {/* Profile card */}
      <Card className="mb-4">
        <CardHeader className="pb-3">
          <div className="flex items-start justify-between">
            <div>
              <CardTitle className="text-lg">{volunteer.name}</CardTitle>
              <p className="text-xs text-muted-foreground">{volunteer.phone}</p>
            </div>
            <AvailabilityBadge status={volunteer.availability} />
          </div>
        </CardHeader>
        <CardContent>
          <div className="space-y-2 text-sm">
            <div className="flex gap-2">
              <span className="w-16 text-muted-foreground">ทักษะ</span>
              <div className="flex flex-wrap gap-1">
                {volunteer.skills.map((s) => (
                  <Badge key={s} variant="secondary" className="text-xs">
                    {s}
                  </Badge>
                ))}
              </div>
            </div>
            <div className="flex gap-2">
              <span className="w-16 text-muted-foreground">พื้นที่</span>
              <span>{volunteer.area}</span>
            </div>
            {volunteer.last_lat != null && volunteer.last_lng != null && (
              <div className="flex gap-2">
                <span className="w-16 text-muted-foreground">GPS</span>
                <span className="font-mono text-xs">
                  {volunteer.last_lat.toFixed(5)},{" "}
                  {volunteer.last_lng.toFixed(5)}
                </span>
              </div>
            )}
          </div>
        </CardContent>
      </Card>

      {/* Message */}
      {message && (
        <div
          className={`mb-4 rounded-lg border px-4 py-3 text-sm ${
            message.type === "success"
              ? "border-emerald-500/20 bg-emerald-500/10 text-emerald-400"
              : "border-destructive/20 bg-destructive/10 text-destructive"
          }`}
        >
          {message.text}
        </div>
      )}

      {/* Last status */}
      {lastStatus && !pendingMatch && (
        <Card className="mb-4 border-muted">
          <CardContent className="pt-4 text-sm text-muted-foreground">
            สถานะล่าสุด:{" "}
            <span className="font-medium text-foreground">{lastStatus}</span>
          </CardContent>
        </Card>
      )}

      {/* Pending match */}
      {pendingMatch ? (
        <Card className="border-yellow-500/30 bg-yellow-500/5">
          <CardHeader className="pb-3">
            <div className="flex items-center gap-2">
              <span className="text-base font-semibold">งานรออยู่</span>
              <Badge className="bg-yellow-500/20 text-yellow-400">รอการตอบรับ</Badge>
            </div>
          </CardHeader>
          <CardContent>
            <div className="space-y-2 text-sm">
              <div className="flex gap-2">
                <span className="w-28 text-muted-foreground">Request ID</span>
                <span className="font-mono">{pendingMatch.request_id}</span>
              </div>
              <div className="flex gap-2">
                <span className="w-28 text-muted-foreground">Match ID</span>
                <span className="font-mono">{pendingMatch.match_id}</span>
              </div>
              {pendingMatch.incident_type && (
                <div className="flex gap-2">
                  <span className="w-28 text-muted-foreground">ประเภทเหตุ</span>
                  <span>{incidentTypeLabel(pendingMatch.incident_type)}</span>
                </div>
              )}
              {pendingMatch.required_skills &&
                pendingMatch.required_skills.length > 0 && (
                  <div className="flex gap-2">
                    <span className="w-28 text-muted-foreground">ทักษะที่ต้องการ</span>
                    <div className="flex flex-wrap gap-1">
                      {pendingMatch.required_skills.map((s) => (
                        <Badge key={s} variant="secondary" className="text-xs">
                          {s}
                        </Badge>
                      ))}
                    </div>
                  </div>
                )}
              <div className="flex gap-2">
                <span className="w-28 text-muted-foreground">จับคู่เมื่อ</span>
                <span className="text-xs">
                  {new Date(pendingMatch.matched_at).toLocaleString("th-TH")}
                </span>
              </div>
            </div>

            <Separator className="my-4" />

            <div className="flex gap-3">
              <Button
                className="flex-1 bg-emerald-600 hover:bg-emerald-700 text-white"
                disabled={actionLoading !== null}
                onClick={() => handleAction("accepted")}
              >
                {actionLoading === "accept" ? "กำลังรับงาน…" : "✓ รับงาน"}
              </Button>
              <Button
                variant="outline"
                className="flex-1 border-red-500/30 text-red-400 hover:bg-red-500/10"
                disabled={actionLoading !== null}
                onClick={() => handleAction("declined")}
              >
                {actionLoading === "decline" ? "กำลังปฏิเสธ…" : "✕ ปฏิเสธ"}
              </Button>
            </div>
          </CardContent>
        </Card>
      ) : (
        !message && (
          <Card className="border-dashed">
            <CardContent className="py-10 text-center text-sm text-muted-foreground">
              ไม่มีงานที่รอการตอบรับ
            </CardContent>
          </Card>
        )
      )}

      {/* Instructions */}
      <p className="mt-6 text-center text-xs text-muted-foreground">
        ลิงก์นี้จะส่งให้คุณทาง SMS / Email เมื่อมีงานที่เหมาะกับคุณ
      </p>
    </div>
  );
}

function AvailabilityBadge({ status }: { status: string }) {
  if (status === "available") {
    return (
      <Badge className="bg-emerald-500/15 text-emerald-400 hover:bg-emerald-500/20">
        พร้อมรับงาน
      </Badge>
    );
  }
  return (
    <Badge className="bg-amber-500/15 text-amber-400 hover:bg-amber-500/20">
      กำลังปฏิบัติงาน
    </Badge>
  );
}

function incidentTypeLabel(type: string): string {
  const labels: Record<string, string> = {
    FLOOD: "น้ำท่วม 🌊",
    FIRE: "ไฟไหม้ 🔥",
    EARTHQUAKE: "แผ่นดินไหว 🏔️",
  };
  return labels[type.toUpperCase()] ?? type;
}
