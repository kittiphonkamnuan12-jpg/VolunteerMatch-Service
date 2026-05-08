"use client";

import { useEffect, useState, useCallback } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { MatchRequestDialog } from "@/components/match-request-dialog";
import { RegisterVolunteerDialog } from "@/components/register-volunteer-dialog";
import { volunteerApi, matchApi, type Volunteer, type Match, type MatchResponse } from "@/lib/api";

// ── Status helpers ────────────────────────────────────────────────────────────

function AvailabilityBadge({ status }: { status: string }) {
  if (status === "available")
    return <Badge className="bg-emerald-500/15 text-emerald-400">พร้อมรับงาน</Badge>;
  return <Badge className="bg-amber-500/15 text-amber-400">กำลังปฏิบัติงาน</Badge>;
}

function MatchStatusBadge({ status }: { status: string }) {
  const map: Record<string, string> = {
    pending: "bg-yellow-500/15 text-yellow-400",
    accepted: "bg-emerald-500/15 text-emerald-400",
    declined: "bg-red-500/15 text-red-400",
    completed: "bg-blue-500/15 text-blue-400",
  };
  const labels: Record<string, string> = {
    pending: "รอรับงาน",
    accepted: "รับงานแล้ว",
    declined: "ปฏิเสธ",
    completed: "เสร็จสิ้น",
  };
  return (
    <Badge className={map[status] ?? "bg-muted text-muted-foreground"}>
      {labels[status] ?? status}
    </Badge>
  );
}

// ── Volunteers Tab ────────────────────────────────────────────────────────────

function VolunteersTab() {
  const [volunteers, setVolunteers] = useState<Volunteer[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [updating, setUpdating] = useState<string | null>(null);
  const [registerOpen, setRegisterOpen] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const data = await volunteerApi.list();
      setVolunteers(data);
    } catch (e) {
      setError(e instanceof Error ? e.message : "โหลดข้อมูลไม่สำเร็จ");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { load(); }, [load]);

  async function toggleAvailability(v: Volunteer) {
    setUpdating(v.volunteer_id);
    const next = v.availability === "available" ? "busy" : "available";
    try {
      await volunteerApi.updateAvailability(v.volunteer_id, next);
      setVolunteers((prev) =>
        prev.map((vol) =>
          vol.volunteer_id === v.volunteer_id ? { ...vol, availability: next } : vol
        )
      );
    } catch (e) {
      alert(e instanceof Error ? e.message : "อัปเดตไม่สำเร็จ");
    } finally {
      setUpdating(null);
    }
  }

  const available = volunteers.filter((v) => v.availability === "available").length;

  return (
    <div className="space-y-4">
      {/* Summary */}
      <div className="grid grid-cols-3 gap-3">
        <Card>
          <CardContent className="pt-4">
            <p className="text-xs text-muted-foreground">ทั้งหมด</p>
            <p className="text-2xl font-bold">{volunteers.length}</p>
          </CardContent>
        </Card>
        <Card>
          <CardContent className="pt-4">
            <p className="text-xs text-muted-foreground">พร้อมรับงาน</p>
            <p className="text-2xl font-bold text-emerald-400">{available}</p>
          </CardContent>
        </Card>
        <Card>
          <CardContent className="pt-4">
            <p className="text-xs text-muted-foreground">กำลังปฏิบัติงาน</p>
            <p className="text-2xl font-bold text-amber-400">{volunteers.length - available}</p>
          </CardContent>
        </Card>
      </div>

      {/* Actions */}
      <div className="flex gap-2">
        <Button onClick={() => setRegisterOpen(true)}>+ ลงทะเบียนอาสาสมัคร</Button>
        <Button variant="outline" onClick={load} disabled={loading}>
          {loading ? "กำลังโหลด…" : "รีเฟรช"}
        </Button>
      </div>

      {error && <p className="text-sm text-destructive">{error}</p>}

      {/* Table */}
      <Card>
        <CardHeader className="pb-2">
          <CardTitle className="text-base">อาสาสมัครทั้งหมด</CardTitle>
        </CardHeader>
        <CardContent className="p-0">
          {loading ? (
            <div className="flex justify-center py-12 text-sm text-muted-foreground">กำลังโหลด…</div>
          ) : volunteers.length === 0 ? (
            <div className="flex flex-col items-center py-12 text-sm text-muted-foreground gap-3">
              <p>ยังไม่มีอาสาสมัคร</p>
              <Button variant="outline" onClick={() => setRegisterOpen(true)}>ลงทะเบียนคนแรก</Button>
            </div>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>ID</TableHead>
                  <TableHead>ชื่อ</TableHead>
                  <TableHead>โทร</TableHead>
                  <TableHead>ทักษะ</TableHead>
                  <TableHead>GPS</TableHead>
                  <TableHead>สถานะ</TableHead>
                  <TableHead>เปลี่ยนสถานะ</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {volunteers.map((v) => (
                  <TableRow key={v.volunteer_id}>
                    <TableCell className="font-mono text-xs">{v.volunteer_id}</TableCell>
                    <TableCell className="font-medium">{v.name}</TableCell>
                    <TableCell className="text-xs text-muted-foreground">{v.phone}</TableCell>
                    <TableCell>
                      <div className="flex flex-wrap gap-1">
                        {v.skills.map((s) => (
                          <Badge key={s} variant="outline" className="text-xs">{s}</Badge>
                        ))}
                      </div>
                    </TableCell>
                    <TableCell className="font-mono text-xs text-muted-foreground">
                      {v.last_lat != null && v.last_lng != null
                        ? `${v.last_lat.toFixed(4)}, ${v.last_lng.toFixed(4)}`
                        : "—"}
                    </TableCell>
                    <TableCell>
                      <AvailabilityBadge status={v.availability} />
                    </TableCell>
                    <TableCell>
                      <Button
                        size="sm"
                        variant={v.availability === "available" ? "outline" : "default"}
                        disabled={updating === v.volunteer_id}
                        onClick={() => toggleAvailability(v)}
                        className="text-xs"
                      >
                        {updating === v.volunteer_id
                          ? "กำลังอัปเดต…"
                          : v.availability === "available"
                          ? "→ กำลังปฏิบัติงาน"
                          : "→ พร้อมรับงาน"}
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>

      <RegisterVolunteerDialog
        open={registerOpen}
        onOpenChange={setRegisterOpen}
        onSuccess={() => { setRegisterOpen(false); load(); }}
      />
    </div>
  );
}

// ── Matches Tab ───────────────────────────────────────────────────────────────

function MatchesTab() {
  const [matches, setMatches] = useState<Match[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [updating, setUpdating] = useState<string | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [resetting, setResetting] = useState(false);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const data = await matchApi.list();
      setMatches(data);
    } catch (e) {
      setError(e instanceof Error ? e.message : "โหลดข้อมูลไม่สำเร็จ");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => { load(); }, [load]);

  async function changeStatus(m: Match, status: string) {
    setUpdating(m.match_id);
    try {
      await matchApi.updateStatus(m.request_id, m.match_id, status);
      setMatches((prev) =>
        prev.map((x) =>
          x.match_id === m.match_id ? { ...x, status: status as Match["status"] } : x
        )
      );
    } catch (e) {
      alert(e instanceof Error ? e.message : "อัปเดตไม่สำเร็จ");
    } finally {
      setUpdating(null);
    }
  }

  function handleMatchCreated(m: MatchResponse) {
    setDialogOpen(false);
    load();
  }

  async function handleReset() {
    if (!confirm("ยืนยันการ Reset?\n\n• ลบการจับคู่ทั้งหมด\n• ตั้งอาสาสมัครทุกคนให้ว่าง\n\nการกระทำนี้ไม่สามารถยกเลิกได้")) return;
    setResetting(true);
    try {
      const res = await fetch("/api/admin/reset", { method: "POST" });
      const data = await res.json();
      if (!res.ok) throw new Error(data.error ?? "Reset ไม่สำเร็จ");
      await load();
      alert(`Reset สำเร็จ\n• ลบการจับคู่: ${data.deleted_matches} รายการ\n• อาสาสมัครว่าง: ${data.volunteers_reset} คน`);
    } catch (e) {
      alert(e instanceof Error ? e.message : "เกิดข้อผิดพลาด");
    } finally {
      setResetting(false);
    }
  }

  const byStatus = (s: string) => matches.filter((m) => m.status === s).length;

  return (
    <div className="space-y-4">
      {/* Summary */}
      <div className="grid grid-cols-4 gap-3">
        {[
          { label: "รอรับงาน", status: "pending", color: "text-yellow-400" },
          { label: "รับงานแล้ว", status: "accepted", color: "text-emerald-400" },
          { label: "ปฏิเสธ", status: "declined", color: "text-red-400" },
          { label: "เสร็จสิ้น", status: "completed", color: "text-blue-400" },
        ].map(({ label, status, color }) => (
          <Card key={status}>
            <CardContent className="pt-4">
              <p className="text-xs text-muted-foreground">{label}</p>
              <p className={`text-2xl font-bold ${color}`}>{byStatus(status)}</p>
            </CardContent>
          </Card>
        ))}
      </div>

      {/* Actions */}
      <div className="flex gap-2">
        <Button onClick={() => setDialogOpen(true)}>🚨 ส่งคำขอจับคู่</Button>
        <Button variant="outline" onClick={load} disabled={loading}>
          {loading ? "กำลังโหลด…" : "รีเฟรช"}
        </Button>
        <Button
          variant="outline"
          className="ml-auto border-red-500/40 text-red-400 hover:bg-red-500/10 hover:border-red-500/70"
          onClick={handleReset}
          disabled={resetting || loading}
        >
          {resetting ? "กำลัง Reset…" : "🗑 Reset ทั้งหมด"}
        </Button>
      </div>

      {error && <p className="text-sm text-destructive">{error}</p>}

      {/* Table */}
      <Card>
        <CardHeader className="pb-2">
          <CardTitle className="text-base">การจับคู่ทั้งหมด</CardTitle>
        </CardHeader>
        <CardContent className="p-0">
          {loading ? (
            <div className="flex justify-center py-12 text-sm text-muted-foreground">กำลังโหลด…</div>
          ) : matches.length === 0 ? (
            <div className="flex flex-col items-center py-12 text-sm text-muted-foreground gap-3">
              <p>ยังไม่มีการจับคู่</p>
              <Button variant="outline" onClick={() => setDialogOpen(true)}>ส่งคำขอแรก</Button>
            </div>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Match ID</TableHead>
                  <TableHead>Request ID</TableHead>
                  <TableHead>อาสาสมัคร</TableHead>
                  <TableHead>ประเภทเหตุการณ์</TableHead>
                  <TableHead>ทักษะที่ต้องการ</TableHead>
                  <TableHead>เวลา</TableHead>
                  <TableHead>สถานะ</TableHead>
                  <TableHead>ดำเนินการ</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {matches.map((m) => (
                  <TableRow key={m.match_id}>
                    <TableCell className="font-mono text-xs">{m.match_id}</TableCell>
                    <TableCell className="font-mono text-xs text-muted-foreground">{m.request_id}</TableCell>
                    <TableCell>
                      <a
                        href={`/volunteer/${m.volunteer_id}`}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="font-mono text-xs text-primary hover:underline"
                      >
                        {m.volunteer_id}
                      </a>
                    </TableCell>
                    <TableCell className="text-xs">{m.incident_type ?? "—"}</TableCell>
                    <TableCell>
                      <div className="flex flex-wrap gap-1">
                        {(m.incident_type
                          ? incidentSkills(m.incident_type)
                          : []
                        ).map((s) => (
                          <Badge key={s} variant="outline" className="text-xs">{s}</Badge>
                        ))}
                      </div>
                    </TableCell>
                    <TableCell className="text-xs text-muted-foreground">
                      {new Date(m.matched_at).toLocaleString("th-TH")}
                    </TableCell>
                    <TableCell>
                      <MatchStatusBadge status={m.status} />
                    </TableCell>
                    <TableCell>
                      {m.status === "pending" ? (
                        <div className="flex gap-1.5">
                          <Button
                            size="sm"
                            className="bg-emerald-600 hover:bg-emerald-700 text-white text-xs"
                            disabled={updating === m.match_id}
                            onClick={() => changeStatus(m, "accepted")}
                          >
                            {updating === m.match_id ? "…" : "✓ รับ"}
                          </Button>
                          <Button
                            size="sm"
                            variant="outline"
                            className="border-red-500/30 text-red-400 hover:bg-red-500/10 text-xs"
                            disabled={updating === m.match_id}
                            onClick={() => changeStatus(m, "declined")}
                          >
                            {updating === m.match_id ? "…" : "✕ ปฏิเสธ"}
                          </Button>
                        </div>
                      ) : m.status === "accepted" ? (
                        <Button
                          size="sm"
                          disabled={updating === m.match_id}
                          onClick={() => changeStatus(m, "completed")}
                          className="text-xs"
                        >
                          {updating === m.match_id ? "กำลังอัปเดต…" : "✓ เสร็จงาน"}
                        </Button>
                      ) : (
                        <span className="text-xs text-muted-foreground">—</span>
                      )}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </CardContent>
      </Card>

      <MatchRequestDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        onSuccess={handleMatchCreated}
      />
    </div>
  );
}

function incidentSkills(type: string): string[] {
  const map: Record<string, string[]> = {
    FLOOD: ["boat", "rescue"],
    FIRE: ["rescue", "first_aid"],
    EARTHQUAKE: ["heavy_lift", "first_aid", "rescue"],
  };
  return map[type.toUpperCase()] ?? ["first_aid"];
}

// ── Main Dashboard ────────────────────────────────────────────────────────────

export default function AdminDashboardPage() {
  return (
    <div className="space-y-4">
      <div>
        <h1 className="text-2xl font-semibold tracking-tight">Dashboard</h1>
        <p className="mt-1 text-sm text-muted-foreground">
          ระบบจัดการอาสาสมัครและการจับคู่งานภัยพิบัติ
        </p>
      </div>

      <Tabs defaultValue="volunteers">
        <TabsList>
          <TabsTrigger value="volunteers">อาสาสมัคร</TabsTrigger>
          <TabsTrigger value="matches">การจับคู่</TabsTrigger>
        </TabsList>
        <TabsContent value="volunteers" className="mt-4">
          <VolunteersTab />
        </TabsContent>
        <TabsContent value="matches" className="mt-4">
          <MatchesTab />
        </TabsContent>
      </Tabs>
    </div>
  );
}
