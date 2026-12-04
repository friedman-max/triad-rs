// Shared by fastify.js and express.js: the pool, validation and SQL, so the two differ only in
// the framework. WORKERS processes (default 2) share the port through node:cluster.
import cluster from "node:cluster";
import pg from "pg";

export function clustered(start) {
  const workers = Number(process.env.WORKERS ?? 2);
  if (cluster.isPrimary && workers > 1) {
    for (let i = 0; i < workers; i++) cluster.fork();
  } else {
    start();
  }
}

export const pool = () => new pg.Pool({ connectionString: process.env.DATABASE_URL, max: Math.ceil(10 / Number(process.env.WORKERS ?? 2)) });

export function validate(body) {
  const title = body?.Create?.title;
  if (typeof title !== "string") return { status: 400, code: "invalid_command", detail: 'send {"Create":{"title":...}}' };
  const trimmed = title.trim();
  const length = [...trimmed].length;
  if (length === 0 || length > 200) return { status: 422, code: "task.invalid_title", detail: "title must be 1 to 200 characters" };
  return { title: trimmed };
}

export async function create(db, id, title) {
  const task = { id, title, status: "Open", version: 1 };
  const result = await db.query(
    "INSERT INTO bench_tasks (id, title, status, version) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
    [task.id, task.title, task.status, task.version],
  );
  return result.rowCount === 0 ? null : task;
}

export async function read(db, id) {
  const result = await db.query("SELECT id, title, status, version FROM bench_tasks WHERE id = $1", [id]);
  return result.rows[0] ?? null;
}
