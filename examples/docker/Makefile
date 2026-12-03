# Run from examples/docker/. `make help` lists targets.
COMPOSE ?= docker compose
APP ?= http://127.0.0.1:8080
ID ?= acc-1

.PHONY: help env build up down clean logs ps config lint demo

help: ## List targets
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-8s %s\n", $$1, $$2}'

env: ## Create .env from .env.example (once)
	@test -f .env || cp .env.example .env

build: env ## Build the bank-server image
	$(COMPOSE) build app

up: env ## Start postgres + ministack + app (detached)
	$(COMPOSE) up --build -d

down: ## Stop the stack (keeps the database volume)
	$(COMPOSE) down

clean: ## Stop the stack and delete the database volume
	$(COMPOSE) down -v

logs: ## Follow app logs
	$(COMPOSE) logs -f app

ps: ## Show container health
	$(COMPOSE) ps

config: env ## Validate docker-compose.yml (no Docker daemon needed)
	$(COMPOSE) config --quiet && echo "compose config OK"

lint: ## Lint the Dockerfile with hadolint
	hadolint Dockerfile

demo: ## Open an account, deposit, read it back, export it to S3
	curl -fsS -X POST $(APP)/accounts/$(ID)/commands -H 'content-type: application/json' \
	  -d '{"Open":{"owner":"ada","overdraft_limit_cents":0}}'; echo
	curl -fsS -X POST $(APP)/accounts/$(ID)/commands -H 'content-type: application/json' \
	  -d '{"Deposit":{"amount_cents":500}}'; echo
	curl -fsS $(APP)/accounts/$(ID); echo
	curl -fsS -X POST $(APP)/accounts/$(ID)/export; echo
