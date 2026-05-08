"use client";

import { useState, useCallback, useEffect } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { MatchRequestDialog } from "@/components/match-request-dialog";
import { matchApi, type Match, type MatchResponse } from "@/lib/api";

const STATUS_LABELS: Record<string, string> = {
  pending: "รอรับงาน",
  accepted: "รับงานแล้ว",
  declined: "ปฏิเสธ",
  completed: "เสร็จสิ้น",
};

const STATUS_COLORS: Record<string, string> = {
  pending: "bg-yellow-500/15 text-yellow-400",
  accepted: "bg-emerald-500/15 text-emerald-400",
  declined: "bg-red-500/15 text-red-400",
  completed: "bg-blue-500/15 text-blue-400",
};

const INCIDENT_LABELS: Record<string, string> = {
  FLOOD: "น้ำท่วม 🌊",
  FIRE: "ไฟไหม้ 🔥",
  EARTHQUAKE: "แผ่นดินไหว 🏔️",
};

function incidentSkills(type: string): string[] {
  const map: Record<string, string[]> = {
    FLOOD: ["boat", "rescue"],
    FIRE: ["rescue", "first_aid"],
    EARTHQUAKE: ["heavy_lift", "first_aid", "rescue"],
  };
  return map[type?.toUpperCase()] ?? ["first_aid"];
}

function StatusBadge({ status }: { status: string }) {
  return (
    <Badge className={STATUS_COLORS[status] ?? "bg-muted text-muted-foreground"}>
      {STATUS_LABELS[status] ?? status}
    </Badge>
  );
}

export default function MatchesPage() {
  const [matches, setMatches] = useState<Match[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [updating, setUpdating] = useState<string | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [filterStatus, setFilterStatus] = useState<string>("all");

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

  useEffect(() => {
    load();
  }, [load]);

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

  function handleMatchCreated(_m: MatchResponse) {
    setDialogOpen(false);
    load();
  }

  const byStatus = (s: string) => matches.filter((m) => m.status === s).length;

  const filtered =
    filterStatus === "all" ? matches : matches.filter((m) => m.status === filterStatus);

  return (
    <>
      <div className="mb-6 flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">การจับคู่ทั้งหมด</h1>
          <p className="mt-1 text-sm text-muted-foreground">
            ดูและจัดการสถานะการจับคู่อาสาสมัครทั้งหมด
          </p>
        </div>
        <div className="flex gap-2">
          <Button variant="outline" onClick={load} disabled={loading}>
            {loading ? "กำลังโหลด…" : "รีเฟรช"}
          </Button>
          <Button onClick={() => setDialogOpen(true)}>🚨 ส่งคำขอจับคู่</Button>
        </div>
      </div>

      {/* Summary cards */}
      <div className="mb-4 grid grid-cols-4 gap-3">
        {[
          { label: "รอรับงาน", status: "pending", color: "text-yellow-400" },
          { label: "รับงานแล้ว", status: "accepted", color: "text-emerald-400" },
          { label: "ปฏิเสธ", status: "declined", color: "text-red-400" },
          { label: "เสร็จสิ้น", status: "completed", color: "text-blue-400" },
        ].map(({ label, status, color }) => (
          <Card
            key={status}
            className={`cursor-pointer transition-opacity ${filterStatus !== "all" && filterStatus !== status ? "opacity-40" : ""}`}
            onClick={() => setFilterStatus(filterStatus === status ? "all" : status)}
          >
            <CardContent className="pt-4">
              <p className="text-xs text-muted-foreground">{label}</p>
              <p className={`text-2xl font-bold ${color}`}>{byStatus(status)}</p>
            </CardContent>
          </Card>
        ))}
      </div>

      {error && <p className="mb-4 text-sm text-destructive">{error}</p>}

      {/* Table */}
      <Card>
        <CardHeader className="flex flex-row items-center justify-between pb-2">
          <CardTitle className="text-base">
            {filterStatus === "all"
              ? `การจับคู่ทั้งหมด (${matches.length})`
              : `${STATUS_LABELS[filterStatus]} (${filtered.length})`}
          </CardTitle>
          {filterStatus !== "all" && (
            <Button variant="ghost" size="sm" onClick={() => setFilterStatus("all")}>
              ล้างตัวกรอง ×
            </Button>
          )}
        </CardHeader>
        <CardContent className="p-0">
          {loading ? (
            <div className="flex justify-center py-12 text-sm text-muted-foreground">
              กำลังโหลด…
            </div>
          ) : filtered.length === 0 ? (
            <div className="flex flex-col items-center py-12 text-sm text-muted-foreground gap-3">
              <p>{filterStatus === "all" ? "ยังไม่มีการจับคู่" : "ไม่มีรายการในสถานะนี้"}</p>
              {filterStatus === "all" && (
                <Button variant="outline" onClick={() => setDialogOpen(true)}>
                  ส่งคำขอแรก
                </Button>
              )}
            </div>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Match ID</TableHead>
                  <TableHead>Request ID</TableHead>
                  <TableHead>อาสาสมัคร</TableHead>
                  <TableHead>เหตุการณ์</TableHead>
                  <TableHead>ทักษะที่ต้องการ</TableHead>
                  <TableHead>เวลา</TableHead>
                  <TableHead>สถานะ</TableHead>
                  <TableHead>ดำเนินการ</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filtered.map((m) => (
                  <TableRow key={m.match_id}>
                    <TableCell className="font-mono text-xs">{m.match_id}</TableCell>
                    <TableCell className="font-mono text-xs text-muted-foreground">
                      {m.request_id}
                    </TableCell>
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
                    <TableCell className="text-xs">
                      {m.incident_type
                        ? (INCIDENT_LABELS[m.incident_type] ?? m.incident_type)
                        : "—"}
                    </TableCell>
                    <TableCell>
                      <div className="flex flex-wrap gap-1">
                        {(m.incident_type ? incidentSkills(m.incident_type) : []).map((s) => (
                          <Badge key={s} variant="outline" className="text-xs">
                            {s}
                          </Badge>
                        ))}
                      </div>
                    </TableCell>
                    <TableCell className="text-xs text-muted-foreground">
                      {new Date(m.matched_at).toLocaleString("th-TH")}
                    </TableCell>
                    <TableCell>
                      <StatusBadge status={m.status} />
                    </TableCell>
                    <TableCell>
                      <ActionButtons
                        match={m}
                        loading={updating === m.match_id}
                        onChangeStatus={changeStatus}
                      />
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
    </>
  );
}

function ActionButtons({
  match,
  loading,
  onChangeStatus,
}: {
  match: Match;
  loading: boolean;
  onChangeStatus: (m: Match, status: string) => void;
}) {
  if (match.status === "pending") {
    return (
      <div className="flex gap-1.5">
        <Button
          size="sm"
          className="bg-emerald-600 hover:bg-emerald-700 text-white text-xs"
          disabled={loading}
          onClick={() => onChangeStatus(match, "accepted")}
        >
          {loading ? "…" : "✓ รับ"}
        </Button>
        <Button
          size="sm"
          variant="outline"
          className="border-red-500/30 text-red-400 hover:bg-red-500/10 text-xs"
          disabled={loading}
          onClick={() => onChangeStatus(match, "declined")}
        >
          {loading ? "…" : "✕ ปฏิเสธ"}
        </Button>
      </div>
    );
  }

  if (match.status === "accepted") {
    return (
      <Button
        size="sm"
        disabled={loading}
        onClick={() => onChangeStatus(match, "completed")}
        className="text-xs"
      >
        {loading ? "กำลังอัปเดต…" : "✓ เสร็จงาน"}
      </Button>
    );
  }

  return <span className="text-xs text-muted-foreground">—</span>;
}
