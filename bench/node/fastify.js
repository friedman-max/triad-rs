import Fastify from "fastify";
import { clustered, create, pool, read, validate } from "./common.js";

clustered(async () => {
  const db = pool();
  const app = Fastify({ logger: false });
  const problem = (reply, p) => reply.code(p.status).type("application/problem+json").send(p);
  app.get("/health", async () => ({ status: "ok" }));
  app.post("/tasks/:id/commands", async (request, reply) => {
    const checked = validate(request.body);
    if (!checked.title) return problem(reply, checked);
    const task = await create(db, request.params.id, checked.title);
    return task ?? problem(reply, { status: 409, code: "task.already_exists", detail: "use a new id" });
  });
  app.get("/tasks/:id", async (request, reply) => {
    const task = await read(db, request.params.id);
    return task ?? problem(reply, { status: 404, code: "not_found", detail: "no such task" });
  });
  await app.listen({ host: "127.0.0.1", port: Number(process.env.PORT ?? 8080) });
});
