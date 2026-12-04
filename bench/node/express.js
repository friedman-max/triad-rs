import express from "express";
import { clustered, create, pool, read, validate } from "./common.js";

clustered(() => {
  const db = pool();
  const app = express();
  app.use(express.json());
  const problem = (res, p) => res.status(p.status).type("application/problem+json").json(p);
  app.get("/health", (req, res) => res.json({ status: "ok" }));
  app.post("/tasks/:id/commands", async (req, res) => {
    const checked = validate(req.body);
    if (!checked.title) return problem(res, checked);
    const task = await create(db, req.params.id, checked.title);
    return task ? res.json(task) : problem(res, { status: 409, code: "task.already_exists", detail: "use a new id" });
  });
  app.get("/tasks/:id", async (req, res) => {
    const task = await read(db, req.params.id);
    return task ? res.json(task) : problem(res, { status: 404, code: "not_found", detail: "no such task" });
  });
  app.listen(Number(process.env.PORT ?? 8080), "127.0.0.1");
});
