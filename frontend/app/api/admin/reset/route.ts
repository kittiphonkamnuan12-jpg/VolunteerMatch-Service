import { Pool } from "pg";
import { NextResponse } from "next/server";

const pool = new Pool({ connectionString: process.env.DATABASE_URL });

export async function POST() {
  const client = await pool.connect();
  try {
    await client.query("BEGIN");
    const { rowCount: deleted } = await client.query("DELETE FROM matches");
    const { rowCount: updated } = await client.query(
      "UPDATE volunteers SET availability = 'available'"
    );
    await client.query("COMMIT");
    return NextResponse.json({ deleted_matches: deleted, volunteers_reset: updated });
  } catch (err) {
    await client.query("ROLLBACK");
    return NextResponse.json(
      { error: String(err) },
      { status: 500 }
    );
  } finally {
    client.release();
  }
}
