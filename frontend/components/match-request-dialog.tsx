"use client";

import { useState } from "react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { matchApi, type MatchResponse } from "@/lib/api";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSuccess?: (match: MatchResponse) => void;
}

const INCIDENT_TYPES = [
  { value: "FLOOD", label: "น้ำท่วม 🌊" },
  { value: "FIRE", label: "ไฟไหม้ 🔥" },
  { value: "EARTHQUAKE", label: "แผ่นดินไหว 🏔️" },
  { value: "OTHER", label: "อื่นๆ (first_aid)" },
];

export function MatchRequestDialog({ open, onOpenChange, onSuccess }: Props) {
  const [form, setForm] = useState({
    request_id: "",
    incident_id: "",
    incident_type: "",
    task_lat: "",
    task_lng: "",
    volunteers_needed: "1",
    description: "",
    requester_email: "",
    requester_phone: "",
  });
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<MatchResponse | null>(null);

  function set(field: string, value: string) {
    setForm((prev) => ({ ...prev, [field]: value }));
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!form.request_id.trim() || !form.incident_type) {
      setError("กรุณาระบุ Request ID และ Incident Type");
      return;
    }
    setLoading(true);
    setError(null);
    setResult(null);
    try {
      const body = {
        request_id: form.request_id.trim(),
        incident_id: form.incident_id.trim() || undefined,
        incident_type: form.incident_type,
        task_lat: form.task_lat ? parseFloat(form.task_lat) : undefined,
        task_lng: form.task_lng ? parseFloat(form.task_lng) : undefined,
        volunteers_needed: parseInt(form.volunteers_needed, 10) || 1,
        description: form.description.trim() || undefined,
        requester_email: form.requester_email.trim() || undefined,
        requester_phone: form.requester_phone.trim() || undefined,
      };
      const match = await matchApi.create(form.request_id.trim(), body);
      setResult(match);
      onSuccess?.(match);
    } catch (err) {
      setError(err instanceof Error ? err.message : "เกิดข้อผิดพลาด");
    } finally {
      setLoading(false);
    }
  }

  function handleClose(v: boolean) {
    if (!v) {
      setResult(null);
      setError(null);
    }
    onOpenChange(v);
  }

  return (
    <Dialog open={open} onOpenChange={handleClose}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>ส่งคำขอจับคู่อาสาสมัคร</DialogTitle>
          <DialogDescription>
            ระบบจะ derive required_skills จาก incident_type และหาอาสาที่ใกล้สุด
            (ภายใน 50km) โดยอัตโนมัติ
          </DialogDescription>
        </DialogHeader>

        {result ? (
          <MatchResult result={result} volunteerId={result.volunteer_id} />
        ) : (
          <form onSubmit={handleSubmit} className="space-y-4">
            <div className="grid grid-cols-2 gap-3">
              <div className="col-span-2 space-y-1.5">
                <Label htmlFor="request_id">Request ID *</Label>
                <Input
                  id="request_id"
                  placeholder="เช่น REQ-00000001"
                  value={form.request_id}
                  onChange={(e) => set("request_id", e.target.value)}
                />
              </div>

              <div className="col-span-2 space-y-1.5">
                <Label htmlFor="incident_type">Incident Type *</Label>
                <Select
                  value={form.incident_type}
                  onValueChange={(v) => set("incident_type", v ?? "")}
                >
                  <SelectTrigger id="incident_type">
                    <SelectValue placeholder="เลือกประเภทเหตุการณ์" />
                  </SelectTrigger>
                  <SelectContent>
                    {INCIDENT_TYPES.map((t) => (
                      <SelectItem key={t.value} value={t.value}>
                        {t.label}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="task_lat">Latitude</Label>
                <Input
                  id="task_lat"
                  type="number"
                  step="any"
                  placeholder="13.7563"
                  value={form.task_lat}
                  onChange={(e) => set("task_lat", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="task_lng">Longitude</Label>
                <Input
                  id="task_lng"
                  type="number"
                  step="any"
                  placeholder="100.5018"
                  value={form.task_lng}
                  onChange={(e) => set("task_lng", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="incident_id">Incident ID</Label>
                <Input
                  id="incident_id"
                  placeholder="INC-001 (optional)"
                  value={form.incident_id}
                  onChange={(e) => set("incident_id", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="volunteers_needed">จำนวนอาสาที่ต้องการ</Label>
                <Input
                  id="volunteers_needed"
                  type="number"
                  min={1}
                  value={form.volunteers_needed}
                  onChange={(e) => set("volunteers_needed", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="requester_email">Email ผู้ขอความช่วยเหลือ</Label>
                <Input
                  id="requester_email"
                  type="email"
                  placeholder="requester@example.com"
                  value={form.requester_email}
                  onChange={(e) => set("requester_email", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="requester_phone">เบอร์โทร</Label>
                <Input
                  id="requester_phone"
                  placeholder="0812345678"
                  value={form.requester_phone}
                  onChange={(e) => set("requester_phone", e.target.value)}
                />
              </div>

              <div className="col-span-2 space-y-1.5">
                <Label htmlFor="description">รายละเอียดสถานการณ์</Label>
                <Textarea
                  id="description"
                  placeholder="อธิบายสถานการณ์เพื่อแจ้งให้อาสาสมัครทราบ…"
                  rows={2}
                  value={form.description}
                  onChange={(e) => set("description", e.target.value)}
                />
              </div>
            </div>

            {error && (
              <p className="text-sm text-destructive">{error}</p>
            )}

            <DialogFooter>
              <Button type="button" variant="outline" onClick={() => handleClose(false)}>
                ยกเลิก
              </Button>
              <Button type="submit" disabled={loading}>
                {loading ? "กำลังจับคู่…" : "ส่งคำขอ"}
              </Button>
            </DialogFooter>
          </form>
        )}

        {result && (
          <DialogFooter>
            <Button onClick={() => handleClose(false)}>ปิด</Button>
          </DialogFooter>
        )}
      </DialogContent>
    </Dialog>
  );
}

function MatchResult({
  result,
  volunteerId,
}: {
  result: MatchResponse;
  volunteerId: string;
}) {
  const volunteerUrl = `/volunteer/${volunteerId}?match_id=${result.match_id}&request_id=${result.match_id.split("-")[0]}`;

  return (
    <div className="space-y-3">
      <div className="rounded-lg border border-emerald-500/20 bg-emerald-500/10 px-4 py-3">
        <p className="text-sm font-medium text-emerald-400">จับคู่สำเร็จ!</p>
      </div>

      <div className="space-y-1.5 text-sm">
        <div className="flex justify-between">
          <span className="text-muted-foreground">Match ID</span>
          <span className="font-mono">{result.match_id}</span>
        </div>
        <div className="flex justify-between">
          <span className="text-muted-foreground">Volunteer</span>
          <span className="font-mono">{result.volunteer_id}</span>
        </div>
        <div className="flex justify-between">
          <span className="text-muted-foreground">สถานะ</span>
          <span>{result.status}</span>
        </div>
        <div className="flex flex-col gap-1">
          <span className="text-muted-foreground">Skills ที่ต้องการ</span>
          <div className="flex flex-wrap gap-1">
            {result.required_skills.map((s) => (
              <span
                key={s}
                className="rounded bg-muted px-1.5 py-0.5 text-xs font-mono"
              >
                {s}
              </span>
            ))}
          </div>
        </div>
      </div>

      <a
        href={volunteerUrl}
        target="_blank"
        rel="noopener noreferrer"
        className="block text-sm text-primary underline-offset-4 hover:underline"
      >
        เปิดหน้า Volunteer App →
      </a>
    </div>
  );
}
