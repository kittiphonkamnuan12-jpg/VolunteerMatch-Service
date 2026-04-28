import Link from "next/link";
import { Separator } from "@/components/ui/separator";

export default function AdminLayout({ children }: { children: React.ReactNode }) {
  return (
    <div className="flex min-h-screen flex-col">
      {/* Navbar */}
      <header className="sticky top-0 z-50 border-b border-border bg-card">
        <div className="mx-auto flex h-14 max-w-7xl items-center gap-6 px-4">
          <Link href="/admin" className="flex items-center gap-2">
            <span className="text-base font-semibold tracking-tight">
              🚨 VolunteerMatch
            </span>
            <span className="rounded bg-primary/10 px-1.5 py-0.5 text-xs font-medium text-primary">
              Admin
            </span>
          </Link>
          <Separator orientation="vertical" className="h-5" />
          <nav className="flex items-center gap-4 text-sm text-muted-foreground">
            <Link
              href="/admin"
              className="transition-colors hover:text-foreground"
            >
              Dashboard
            </Link>
            <Link
              href="/admin/volunteers"
              className="transition-colors hover:text-foreground"
            >
              อาสาสมัคร
            </Link>
            <Link
              href="/admin/matches"
              className="transition-colors hover:text-foreground"
            >
              การจับคู่
            </Link>
          </nav>
        </div>
      </header>

      {/* Content */}
      <main className="mx-auto w-full max-w-7xl flex-1 px-4 py-6">
        {children}
      </main>
    </div>
  );
}
