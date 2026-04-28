"use client";

import { useState } from "react";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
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

export default function VolunteersPage() {
  const [volunteerId, setVolunteerId] = useState("");
  const [volunteer, setVolunteer] = useState<Volunteer | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [registerOpen, setRegisterOpen] = useState(false);

  async function handleLookup(e: React.FormEvent) {
    e.preventDefault();
    if (!volunteerId.trim()) return;
    setLoading(true);
    setError(null);
    setVolunteer(null);
    try {
      const data = await volunteerApi.getProfile(volunteerId.trim());
      setVolunteer(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : "ไม่พบอาสาสมัคร");
    } finally {
      setLoading(false);
    }
  }

  return (
    <>
      <div className="mb-6 flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">อาสาสมัคร</h1>
          <p className="mt-1 text-sm text-muted-foreground">
            ค้นหาและดูโปรไฟล์อาสาสมัคร
          </p>
        </div>
        <Button onClick={() => setRegisterOpen(true)}>+ ลงทะเบียนใหม่</Button>
      </div>

      {/* Lookup card */}
      <Card className="mb-6">
        <CardHeader>
          <CardTitle className="text-base">ค้นหาอาสาสมัคร</CardTitle>
        </CardHeader>
        <CardContent>
          <form onSubmit={handleLookup} className="flex gap-3">
            <div className="flex-1">
              <Label htmlFor="vid" className="sr-only">
                Volunteer ID
              </Label>
              <Input
                id="vid"
                placeholder="เช่น VOL-00000001"
                value={volunteerId}
                onChange={(e) => setVolunteerId(e.target.value)}
              />
            </div>
            <Button type="submit" disabled={loading}>
              {loading ? "กำลังค้นหา…" : "ค้นหา"}
            </Button>
          </form>
          {error && (
            <p className="mt-2 text-sm text-destructive">{error}</p>
          )}
        </CardContent>
      </Card>

      {/* Result */}
      {volunteer && (
        <Card>
          <CardHeader className="flex flex-row items-start justify-between pb-3">
            <div>
              <CardTitle className="text-lg">{volunteer.name}</CardTitle>
              <p className="mt-0.5 font-mono text-xs text-muted-foreground">
                {volunteer.volunteer_id}
              </p>
            </div>
            <AvailabilityBadge status={volunteer.availability} />
          </CardHeader>
          <CardContent>
            <Table>
              <TableBody>
                <TableRow>
                  <TableHead className="w-32">โทรศัพท์</TableHead>
                  <TableCell>{volunteer.phone}</TableCell>
                </TableRow>
                <TableRow>
                  <TableHead>อีเมล</TableHead>
                  <TableCell>{volunteer.email ?? "—"}</TableCell>
                </TableRow>
                <TableRow>
                  <TableHead>พื้นที่</TableHead>
                  <TableCell>{volunteer.area}</TableCell>
                </TableRow>
                <TableRow>
                  <TableHead>ทักษะ</TableHead>
                  <TableCell>
                    <div className="flex flex-wrap gap-1.5">
                      {volunteer.skills.map((s) => (
                        <Badge key={s} variant="secondary">
                          {s}
                        </Badge>
                      ))}
                    </div>
                  </TableCell>
                </TableRow>
                <TableRow>
                  <TableHead>GPS</TableHead>
                  <TableCell className="font-mono text-xs">
                    {volunteer.last_lat != null && volunteer.last_lng != null
                      ? `${volunteer.last_lat.toFixed(5)}, ${volunteer.last_lng.toFixed(5)}`
                      : "—"}
                  </TableCell>
                </TableRow>
                <TableRow>
                  <TableHead>ลงทะเบียน</TableHead>
                  <TableCell className="text-xs text-muted-foreground">
                    {new Date(volunteer.created_at).toLocaleString("th-TH")}
                  </TableCell>
                </TableRow>
              </TableBody>
            </Table>

            {/* Volunteer App link */}
            <div className="mt-4">
              <a
                href={`/volunteer/${volunteer.volunteer_id}`}
                target="_blank"
                rel="noopener noreferrer"
                className="text-sm text-primary underline-offset-4 hover:underline"
              >
                เปิดหน้า Volunteer App →
              </a>
            </div>
          </CardContent>
        </Card>
      )}

      <RegisterVolunteerDialog
        open={registerOpen}
        onOpenChange={setRegisterOpen}
        onSuccess={(id) => {
          setVolunteerId(id);
          setRegisterOpen(false);
        }}
      />
    </>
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
