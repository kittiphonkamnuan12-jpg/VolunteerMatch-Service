"use client";

import { useState, useCallback, useEffect } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { RegisterVolunteerDialog } from "@/components/register-volunteer-dialog";
import { volunteerApi, type Volunteer } from "@/lib/api";

function AvailabilityBadge({ status }: { status: string }) {
  if (status === "available") {
    return (
      <Badge className="bg-emerald-500/15 text-emerald-400">พร้อมรับงาน</Badge>
    );
  }
  return (
    <Badge className="bg-amber-500/15 text-amber-400">กำลังปฏิบัติงาน</Badge>
  );
}

export default function VolunteersPage() {
  const [volunteers, setVolunteers] = useState<Volunteer[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [updating, setUpdating] = useState<string | null>(null);
  const [registerOpen, setRegisterOpen] = useState(false);
  const [search, setSearch] = useState("");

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

  useEffect(() => {
    load();
  }, [load]);

  async function toggleAvailability(v: Volunteer) {
    setUpdating(v.volunteer_id);
    const next = v.availability === "available" ? "busy" : "available";
    try {
      await volunteerApi.updateAvailability(v.volunteer_id, next);
      setVolunteers((prev) =>
        prev.map((vol) =>
          vol.volunteer_id === v.volunteer_id
            ? { ...vol, availability: next }
            : vol
        )
      );
    } catch (e) {
      alert(e instanceof Error ? e.message : "อัปเดตไม่สำเร็จ");
    } finally {
      setUpdating(null);
    }
  }

  const available = volunteers.filter((v) => v.availability === "available").length;

  const filtered = search.trim()
    ? volunteers.filter(
        (v) =>
          v.name.toLowerCase().includes(search.toLowerCase()) ||
          v.volunteer_id.toLowerCase().includes(search.toLowerCase()) ||
          v.phone.includes(search) ||
          v.area.toLowerCase().includes(search.toLowerCase()) ||
          v.skills.some((s) => s.toLowerCase().includes(search.toLowerCase()))
      )
    : volunteers;

  return (
    <>
      <div className="mb-6 flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">อาสาสมัคร</h1>
          <p className="mt-1 text-sm text-muted-foreground">
            ดูและจัดการอาสาสมัครทั้งหมดในระบบ
          </p>
        </div>
        <div className="flex gap-2">
          <Button variant="outline" onClick={load} disabled={loading}>
            {loading ? "กำลังโหลด…" : "รีเฟรช"}
          </Button>
          <Button onClick={() => setRegisterOpen(true)}>+ ลงทะเบียนใหม่</Button>
        </div>
      </div>

      {/* Summary */}
      <div className="mb-4 grid grid-cols-3 gap-3">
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
            <p className="text-2xl font-bold text-amber-400">
              {volunteers.length - available}
            </p>
          </CardContent>
        </Card>
      </div>

      {/* Search */}
      <div className="mb-4">
        <Input
          placeholder="ค้นหาด้วย ชื่อ / ID / เบอร์โทร / พื้นที่ / ทักษะ…"
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      </div>

      {error && <p className="mb-4 text-sm text-destructive">{error}</p>}

      {/* Table */}
      <Card>
        <CardHeader className="pb-2">
          <CardTitle className="text-base">
            {search ? `ผลการค้นหา (${filtered.length})` : `อาสาสมัครทั้งหมด (${volunteers.length})`}
          </CardTitle>
        </CardHeader>
        <CardContent className="p-0">
          {loading ? (
            <div className="flex justify-center py-12 text-sm text-muted-foreground">
              กำลังโหลด…
            </div>
          ) : filtered.length === 0 ? (
            <div className="flex flex-col items-center py-12 text-sm text-muted-foreground gap-3">
              <p>{search ? "ไม่พบอาสาสมัครที่ตรงกับการค้นหา" : "ยังไม่มีอาสาสมัคร"}</p>
              {!search && (
                <Button variant="outline" onClick={() => setRegisterOpen(true)}>
                  ลงทะเบียนคนแรก
                </Button>
              )}
            </div>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>ID</TableHead>
                  <TableHead>ชื่อ</TableHead>
                  <TableHead>โทร</TableHead>
                  <TableHead>อีเมล</TableHead>
                  <TableHead>พื้นที่</TableHead>
                  <TableHead>ทักษะ</TableHead>
                  <TableHead>GPS</TableHead>
                  <TableHead>สถานะ</TableHead>
                  <TableHead>เปลี่ยนสถานะ</TableHead>
                  <TableHead>โปรไฟล์</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {filtered.map((v) => (
                  <TableRow key={v.volunteer_id}>
                    <TableCell className="font-mono text-xs">{v.volunteer_id}</TableCell>
                    <TableCell className="font-medium">{v.name}</TableCell>
                    <TableCell className="text-xs text-muted-foreground">{v.phone}</TableCell>
                    <TableCell className="text-xs text-muted-foreground">
                      {v.email ?? "—"}
                    </TableCell>
                    <TableCell className="text-xs">{v.area}</TableCell>
                    <TableCell>
                      <div className="flex flex-wrap gap-1">
                        {v.skills.map((s) => (
                          <Badge key={s} variant="outline" className="text-xs">
                            {s}
                          </Badge>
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
                        className="text-xs whitespace-nowrap"
                      >
                        {updating === v.volunteer_id
                          ? "กำลังอัปเดต…"
                          : v.availability === "available"
                          ? "→ ปฏิบัติงาน"
                          : "→ พร้อมรับงาน"}
                      </Button>
                    </TableCell>
                    <TableCell>
                      <a
                        href={`/volunteer/${v.volunteer_id}`}
                        target="_blank"
                        rel="noopener noreferrer"
                        className="text-xs text-primary hover:underline"
                      >
                        ดู →
                      </a>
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
        onSuccess={() => {
          setRegisterOpen(false);
          load();
        }}
      />
    </>
  );
}
