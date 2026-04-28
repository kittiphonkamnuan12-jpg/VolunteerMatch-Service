"use client";

import { useState } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { MatchRequestDialog } from "@/components/match-request-dialog";
import { type MatchResponse } from "@/lib/api";

export default function MatchesPage() {
  const [dialogOpen, setDialogOpen] = useState(false);
  const [results, setResults] = useState<MatchResponse[]>([]);

  function handleMatchCreated(m: MatchResponse) {
    setResults((prev) => [m, ...prev]);
  }

  return (
    <>
      <div className="mb-6 flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">การจับคู่</h1>
          <p className="mt-1 text-sm text-muted-foreground">
            ส่งคำขอจับคู่อาสาสมัครกับเหตุการณ์ฉุกเฉิน
          </p>
        </div>
        <Button onClick={() => setDialogOpen(true)}>🚨 ส่งคำขอจับคู่</Button>
      </div>

      {/* Results */}
      {results.length === 0 ? (
        <Card>
          <CardContent className="flex flex-col items-center justify-center py-16 text-center">
            <p className="text-sm text-muted-foreground">
              ยังไม่มีการจับคู่ในเซสชันนี้
            </p>
            <Button
              variant="outline"
              className="mt-4"
              onClick={() => setDialogOpen(true)}
            >
              ส่งคำขอแรก
            </Button>
          </CardContent>
        </Card>
      ) : (
        <div className="space-y-3">
          {results.map((m) => (
            <MatchCard key={m.match_id} match={m} />
          ))}
        </div>
      )}

      <MatchRequestDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        onSuccess={handleMatchCreated}
      />
    </>
  );
}

function MatchCard({ match }: { match: MatchResponse }) {
  return (
    <Card>
      <CardHeader className="flex flex-row items-start justify-between pb-2">
        <div>
          <CardTitle className="text-sm font-medium font-mono">
            {match.match_id}
          </CardTitle>
          <p className="mt-0.5 text-xs text-muted-foreground font-mono">
            Volunteer: {match.volunteer_id}
          </p>
        </div>
        <StatusBadge status={match.status} />
      </CardHeader>
      <CardContent>
        <div className="flex flex-wrap gap-2">
          {match.required_skills.map((s) => (
            <Badge key={s} variant="outline" className="text-xs">
              {s}
            </Badge>
          ))}
        </div>
        <div className="mt-2 flex items-center justify-between">
          <span className="text-xs text-muted-foreground">
            {new Date(match.matched_at).toLocaleString("th-TH")}
          </span>
          <a
            href={`/volunteer/${match.volunteer_id}`}
            target="_blank"
            rel="noopener noreferrer"
            className="text-xs text-primary underline-offset-4 hover:underline"
          >
            เปิดหน้า Volunteer →
          </a>
        </div>
        {match.note && (
          <p className="mt-1 text-xs text-muted-foreground italic">{match.note}</p>
        )}
      </CardContent>
    </Card>
  );
}

function StatusBadge({ status }: { status: string }) {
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
  const cls = map[status] ?? "bg-muted text-muted-foreground";
  return <Badge className={`${cls} hover:${cls}`}>{labels[status] ?? status}</Badge>;
}
