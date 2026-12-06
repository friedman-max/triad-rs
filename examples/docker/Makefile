# Run from examples/docker/. `make help` lists targets.
# COMPOSE can be `docker compose` or `podman compose`.
COMPOSE ?= docker compose
APP ?= http://127.0.0.1:8080
ID ?= acc-1
# Host address of the published MiniStack port. Terraform refuses any other host.
TF_ENDPOINT ?= http://127.0.0.1:4566

.PHONY: help env build up down clean logs ps config lint demo tf reset

help: ## List targets
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | awk -F':.*## ' '{printf "  %-8s %s\n", $$1, $$2}'

env: ## Create .env from .env.example (once)
	@test -f .env || cp .env.example .env

build: env ## Build the bank-server image
	$(COMPOSE) build app

up: env ## Start postgres + ministack, apply local Terraform, then the app
	$(COMPOSE) up -d postgres ministack
	@i=0; \
	while [ $$i -lt 60 ]; do \
	  curl -fsS $(TF_ENDPOINT)/_ministack/health >/dev/null 2>&1 && break; \
	  i=$$((i+1)); sleep 1; \
	done
	curl -fsS $(TF_ENDPOINT)/_ministack/health >/dev/null
	$(MAKE) tf
	$(COMPOSE) up --build -d app

# Bucket and queue names come from .env, the same file Compose gives the app.
# The endpoint stays the published host port: inside the app it is http://ministack:4566.
tf: env ## Apply local Terraform to MiniStack (dummy key, local endpoint only)
	set -a; . ./.env; set +a; \
	AWS_ENDPOINT_URL=$(TF_ENDPOINT) ../local-ministack/setup.sh

reset: ## Reset MiniStack, drop local state, and apply Terraform again
	curl -fsS -X POST $(TF_ENDPOINT)/_ministack/reset >/dev/null
	rm -f ../aws-deploy/envs/local/terraform.tfstate ../aws-deploy/envs/local/terraform.tfstate.backup
	$(MAKE) tf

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
