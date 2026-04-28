"use client";

import { useState } from "react";
import Link from "next/link";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { MatchRequestDialog } from "@/components/match-request-dialog";
import { RegisterVolunteerDialog } from "@/components/register-volunteer-dialog";

export default function AdminDashboardPage() {
  const [matchDialogOpen, setMatchDialogOpen] = useState(false);
  const [registerDialogOpen, setRegisterDialogOpen] = useState(false);

  return (
    <>
      {/* Header */}
      <div className="mb-6 flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-semibold tracking-tight">Dashboard</h1>
          <p className="mt-1 text-sm text-muted-foreground">
            ระบบจัดการอาสาสมัครและการจับคู่งานภัยพิบัติ
          </p>
        </div>
        <div className="flex gap-2">
          <Button variant="outline" onClick={() => setRegisterDialogOpen(true)}>
            + ลงทะเบียนอาสาสมัคร
          </Button>
          <Button onClick={() => setMatchDialogOpen(true)}>
            🚨 ส่งคำขอจับคู่
          </Button>
        </div>
      </div>

      {/* Quick nav cards */}
      <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
        <Link href="/admin/volunteers">
          <Card className="cursor-pointer transition-colors hover:bg-card/80">
            <CardHeader className="pb-2">
              <CardDescription>อาสาสมัคร</CardDescription>
              <CardTitle className="text-xl">จัดการอาสาสมัคร</CardTitle>
            </CardHeader>
            <CardContent>
              <p className="text-sm text-muted-foreground">
                ดูโปรไฟล์ สถานะ และ GPS ของอาสาสมัครทั้งหมด
              </p>
              <div className="mt-3 flex gap-2">
                <Badge variant="secondary">ลงทะเบียนใหม่</Badge>
                <Badge variant="secondary">ดูตำแหน่ง GPS</Badge>
              </div>
            </CardContent>
          </Card>
        </Link>

        <Link href="/admin/matches">
          <Card className="cursor-pointer transition-colors hover:bg-card/80">
            <CardHeader className="pb-2">
              <CardDescription>การจับคู่</CardDescription>
              <CardTitle className="text-xl">ส่ง Match Request</CardTitle>
            </CardHeader>
            <CardContent>
              <p className="text-sm text-muted-foreground">
                ส่งคำขอจับคู่อาสาสมัครกับเหตุการณ์ฉุกเฉิน ดูสถานะ และ
                จัดการผลการจับคู่
              </p>
              <div className="mt-3 flex gap-2">
                <Badge variant="secondary">Auto-match GPS</Badge>
                <Badge variant="secondary">Re-match อัตโนมัติ</Badge>
              </div>
            </CardContent>
          </Card>
        </Link>
      </div>

      {/* How it works */}
      <Card className="mt-6">
        <CardHeader>
          <CardTitle className="text-base">วิธีการทำงาน</CardTitle>
        </CardHeader>
        <CardContent>
          <ol className="space-y-2 text-sm text-muted-foreground">
            <li>
              <span className="font-medium text-foreground">1. ส่ง Match Request</span>
              {" — "}ระบุ request_id, incident_type, GPS และจำนวนอาสาที่ต้องการ
            </li>
            <li>
              <span className="font-medium text-foreground">2. Auto-match</span>
              {" — "}ระบบ derive required_skills จาก incident_type แล้วเลือกอาสาที่ใกล้สุด (ภายใน 50km)
            </li>
            <li>
              <span className="font-medium text-foreground">3. Volunteer รับงาน</span>
              {" — "}อาสาสมัคร accept หรือ decline ผ่านหน้า Volunteer App
            </li>
            <li>
              <span className="font-medium text-foreground">4. Re-match อัตโนมัติ</span>
              {" — "}ถ้า decline ระบบหาคนถัดไปให้เองจนกว่าจะหมด candidates
            </li>
          </ol>
        </CardContent>
      </Card>

      {/* Dialogs */}
      <MatchRequestDialog
        open={matchDialogOpen}
        onOpenChange={setMatchDialogOpen}
      />
      <RegisterVolunteerDialog
        open={registerDialogOpen}
        onOpenChange={setRegisterDialogOpen}
      />
    </>
  );
}
