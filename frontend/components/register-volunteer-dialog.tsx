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
import { Badge } from "@/components/ui/badge";
import { volunteerApi } from "@/lib/api";

const SKILL_OPTIONS = [
  "driving",
  "first_aid",
  "rescue",
  "boat",
  "heavy_lift",
  "medical",
  "communication",
];

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSuccess?: (volunteerId: string) => void;
}

export function RegisterVolunteerDialog({ open, onOpenChange, onSuccess }: Props) {
  const [form, setForm] = useState({
    name: "",
    phone: "",
    email: "",
    area: "",
    skills: [] as string[],
  });
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [created, setCreated] = useState<{ volunteer_id: string; name: string } | null>(null);

  function set(field: string, value: string) {
    setForm((prev) => ({ ...prev, [field]: value }));
  }

  function toggleSkill(skill: string) {
    setForm((prev) => ({
      ...prev,
      skills: prev.skills.includes(skill)
        ? prev.skills.filter((s) => s !== skill)
        : [...prev.skills, skill],
    }));
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault();
    if (!form.name.trim() || !form.phone.trim() || form.skills.length === 0) {
      setError("กรุณากรอกชื่อ เบอร์โทร และเลือกทักษะอย่างน้อย 1 อย่าง");
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const result = await volunteerApi.register({
        name: form.name.trim(),
        phone: form.phone.trim(),
        email: form.email.trim() || undefined,
        skills: form.skills,
        area: form.area.trim() || "ไม่ระบุ",
      });
      setCreated(result);
      onSuccess?.(result.volunteer_id);
    } catch (err) {
      setError(err instanceof Error ? err.message : "เกิดข้อผิดพลาด");
    } finally {
      setLoading(false);
    }
  }

  function handleClose(v: boolean) {
    if (!v) {
      setCreated(null);
      setError(null);
      setForm({ name: "", phone: "", email: "", area: "", skills: [] });
    }
    onOpenChange(v);
  }

  return (
    <Dialog open={open} onOpenChange={handleClose}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>ลงทะเบียนอาสาสมัคร</DialogTitle>
          <DialogDescription>
            กรอกข้อมูลอาสาสมัครใหม่เข้าสู่ระบบ
          </DialogDescription>
        </DialogHeader>

        {created ? (
          <div className="space-y-3">
            <div className="rounded-lg border border-emerald-500/20 bg-emerald-500/10 px-4 py-3">
              <p className="text-sm font-medium text-emerald-400">
                ลงทะเบียนสำเร็จ!
              </p>
            </div>
            <div className="space-y-1.5 text-sm">
              <div className="flex justify-between">
                <span className="text-muted-foreground">ชื่อ</span>
                <span>{created.name}</span>
              </div>
              <div className="flex justify-between">
                <span className="text-muted-foreground">Volunteer ID</span>
                <span className="font-mono">{created.volunteer_id}</span>
              </div>
            </div>
            <a
              href={`/volunteer/${created.volunteer_id}`}
              target="_blank"
              rel="noopener noreferrer"
              className="block text-sm text-primary underline-offset-4 hover:underline"
            >
              เปิดหน้า Volunteer App →
            </a>
            <DialogFooter>
              <Button onClick={() => handleClose(false)}>ปิด</Button>
            </DialogFooter>
          </div>
        ) : (
          <form onSubmit={handleSubmit} className="space-y-4">
            <div className="grid grid-cols-2 gap-3">
              <div className="col-span-2 space-y-1.5">
                <Label htmlFor="name">ชื่อ-นามสกุล *</Label>
                <Input
                  id="name"
                  placeholder="สมชาย ใจดี"
                  value={form.name}
                  onChange={(e) => set("name", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="phone">เบอร์โทรศัพท์ *</Label>
                <Input
                  id="phone"
                  placeholder="0812345678"
                  value={form.phone}
                  onChange={(e) => set("phone", e.target.value)}
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="area">พื้นที่</Label>
                <Input
                  id="area"
                  placeholder="กรุงเทพฯ"
                  value={form.area}
                  onChange={(e) => set("area", e.target.value)}
                />
              </div>

              <div className="col-span-2 space-y-1.5">
                <Label htmlFor="email">อีเมล (optional)</Label>
                <Input
                  id="email"
                  type="email"
                  placeholder="example@email.com"
                  value={form.email}
                  onChange={(e) => set("email", e.target.value)}
                />
              </div>

              <div className="col-span-2 space-y-2">
                <Label>ทักษะ * (เลือกได้หลายอย่าง)</Label>
                <div className="flex flex-wrap gap-2">
                  {SKILL_OPTIONS.map((skill) => (
                    <button
                      key={skill}
                      type="button"
                      onClick={() => toggleSkill(skill)}
                      className="cursor-pointer"
                    >
                      <Badge
                        variant={form.skills.includes(skill) ? "default" : "outline"}
                        className="transition-colors"
                      >
                        {skill}
                      </Badge>
                    </button>
                  ))}
                </div>
              </div>
            </div>

            {error && (
              <p className="text-sm text-destructive">{error}</p>
            )}

            <DialogFooter>
              <Button
                type="button"
                variant="outline"
                onClick={() => handleClose(false)}
              >
                ยกเลิก
              </Button>
              <Button type="submit" disabled={loading}>
                {loading ? "กำลังลงทะเบียน…" : "ลงทะเบียน"}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
