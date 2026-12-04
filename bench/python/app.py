"""The benchmark contract on FastAPI + asyncpg, served by uvicorn (uvloop, httptools)."""
import os

import asyncpg
from fastapi import FastAPI, Request
from fastapi.responses import JSONResponse

app = FastAPI()
pool: asyncpg.Pool | None = None


@app.on_event("startup")
async def startup() -> None:
    global pool
    workers = int(os.environ.get("WORKERS", "2"))
    pool = await asyncpg.create_pool(os.environ["DATABASE_URL"], min_size=1, max_size=max(1, 10 // workers))


def problem(status: int, code: str, detail: str) -> JSONResponse:
    return JSONResponse({"status": status, "code": code, "detail": detail}, status_code=status,
                        media_type="application/problem+json")


@app.get("/health")
async def health() -> dict:
    return {"status": "ok"}


@app.post("/tasks/{task_id}/commands")
async def create(task_id: str, request: Request):
    body = await request.json()
    title = body.get("Create", {}).get("title") if isinstance(body, dict) else None
    if not isinstance(title, str):
        return problem(400, "invalid_command", 'send {"Create":{"title":...}}')
    title = title.strip()
    if not 1 <= len(title) <= 200:
        return problem(422, "task.invalid_title", "title must be 1 to 200 characters")
    task = {"id": task_id, "title": title, "status": "Open", "version": 1}
    result = await pool.execute(
        "INSERT INTO bench_tasks (id, title, status, version) VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
        task_id, title, "Open", 1)
    if result.endswith(" 0"):
        return problem(409, "task.already_exists", "use a new id")
    return task


@app.get("/tasks/{task_id}")
async def read(task_id: str):
    row = await pool.fetchrow("SELECT id, title, status, version FROM bench_tasks WHERE id = $1", task_id)
    if row is None:
        return problem(404, "not_found", "no such task")
    return dict(row)
