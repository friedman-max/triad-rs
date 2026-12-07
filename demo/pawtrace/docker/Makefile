# Run from demo/pawtrace/docker/. `make help` lists targets.
COMPOSE ?= docker compose
# psql inside the Postgres container, as the demo user, on the demo database.
PSQL = $(COMPOSE) exec postgres sh -c 'psql -U "$$POSTGRES_USER" -d "$$POSTGRES_DB" "$$@"' psql

.PHONY: help env build up down reseed logs ps psql events bench config lint

help: ## List targets
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-8s %s\n", $$1, $$2}'

env: ## Create .env from .env.example (once)
	@test -f .env || cp .env.example .env

build: env ## Build the pawtrace-web image
	$(COMPOSE) build app

up: env ## Start Postgres and the app (detached); the first start seeds
	$(COMPOSE) up --build -d
	@echo "shop http://127.0.0.1:3000  back office /admin  inspector /_triad (APP_PORT in .env moves it)"

down: ## Stop the stack (keeps the database)
	$(COMPOSE) down

reseed: env ## Delete the database volume and start again with a fresh month of history
	$(COMPOSE) down -v
	$(COMPOSE) up --build -d

logs: ## Follow the app's logs
	$(COMPOSE) logs -f app

ps: ## Show container health
	$(COMPOSE) ps

psql: ## Open psql on the demo database
	$(PSQL)

events: ## Count the stored events per aggregate, and show the newest ten
	$(PSQL) -c "select aggregate, count(*) as events from triad_log group by 1 order by 2 desc"
	$(PSQL) -c "select position, aggregate, stream_id, event_type, actor from triad_log order by position desc limit 10"

# The app's port on this machine (APP_PORT in .env, else 3000).
APP_PORT ?= $(shell sed -n 's/^APP_PORT=//p' .env 2>/dev/null | head -n 1)
BENCH_URL ?= http://127.0.0.1:$(or $(APP_PORT),3000)

bench: ## Time five requests each to /, /admin (a redirect when signed out) and /_triad, in seconds
	@for path in / /admin /_triad; do \
		printf '%-14s' "$$path"; \
		for n in 1 2 3 4 5; do \
			curl -s -o /dev/null -w ' %{time_total}' "$(BENCH_URL)$$path" || printf ' failed'; \
		done; \
		echo; \
	done

config: env ## Validate docker-compose.yml (no Docker daemon needed)
	$(COMPOSE) config --quiet && echo "compose config OK"

lint: ## Lint the Dockerfile with hadolint
	hadolint Dockerfile
