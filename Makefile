.DEFAULT_GOAL := help

CARGO ?= rustup run 1.97.1 cargo
export PATH := $(CURDIR)/packages/audit/.venv/bin:$(PATH)
# Migration tests reject symlinked ancestors such as the macOS /var alias.
export TMPDIR := $(shell cd "$${TMPDIR:-/tmp}" && pwd -P)
# Share compiler results via .cargo/config.toml. Cargo locks and deployable libraries stay local.
export CARGO_TARGET_DIR ?= $(CURDIR)/packages/engine/target/cargo
RUST_DIR := packages/engine

.PHONY: help archcheck comment-language-check ci-preflight fmt rust rust-check dev-check companion-agent-check companion-agent-integration agent-planner agent-gates godot-build godot-export-linux godot-check godot-asset-check godot-project-check godot-smoke godot-capability-check
.PHONY: ci-rust-quality ci-integration-server
.PHONY: install-hooks check-changed install-rust-cache rust-cache-stats

install-hooks:
	@set -e; current=$$(git config --get core.hooksPath || :); \
	if [ "$$current" = scripts/ci ]; then exit 0; fi; \
	if [ -n "$$current" ]; then echo "Existing hooks path: $$current" >&2; exit 1; fi; \
	for hook in "$$(git rev-parse --git-path hooks)"/*; do \
		case "$$hook" in *.sample) continue ;; esac; \
		if [ -f "$$hook" ] && [ -x "$$hook" ]; then echo "Existing hook: $$hook" >&2; exit 1; fi; \
	done; \
	test -x scripts/ci/pre-commit; git config --local core.hooksPath scripts/ci

check-changed:
	python3 scripts/ci/check-changed.py

help:
	@printf '%s\n' \
		'Common commands:' \
		'  make install-hooks             Enable staged formatting and whitespace checks' \
		'  make check-changed             Run tests related to working tree changes' \
		'  make install-rust-cache        Enable local Rust artifact reuse across Mornlea worktrees' \
		'  make rust-cache-stats          Show shared Rust cache hits and disk usage' \
		'  make ci-preflight              Check local tools, hooks, comments, and repository audits' \
		'  make ci-rust-quality           Run pinned Rust formatting, lint, and unit gates' \
		'  make ci-integration-server     Run companion agent checks and Rust/Python process contracts' \
		'  make archcheck                 Run repository architecture and governance audits' \
		'  make comment-language-check    Check active source comment language and task ID rules' \
		'  make rust                      Build and stage the pinned Rust engine library' \
		'  make rust-check                Run Rust fmt, clippy, and workspace tests' \
		'  make companion-agent-check     Run companion agent locked sync, ruff, mypy, and pytest' \
		'  make companion-agent-integration Run offline Rust/Python companion agent process contracts' \
		'  make godot-build               Build the offline Godot desktop GDExtension' \
		'  make godot-export-linux        Export and verify the Linux production catalog' \
		'  make godot-check               Load the Godot project headlessly' \
		'  make godot-asset-check         Verify generated Godot assets match their inputs' \
		'  make godot-project-check       Validate the Godot project structure' \
		'  make godot-smoke               Run 100-iteration isolated Godot headless smoke' \
		'  make godot-capability-check    Validate disabled coarse capability reservations' \
		'  make fmt                       Format all Rust sources' \
		'  make agent-planner             Run the planner agent prompt' \
		'  make agent-gates               Alias for check-changed' \
		'  make help                      Show this help'

install-rust-cache:
	scripts/engine/rust-cache.sh --install

rust-cache-stats:
	scripts/engine/rust-cache.sh --stats

rust:
	cd $(RUST_DIR) && $(CARGO) build --locked --release
	scripts/engine/deploy-dylib.sh "$(CARGO_TARGET_DIR)/release" "$(RUST_DIR)/target/release"

rust-check:
	cd $(RUST_DIR) && $(CARGO) fmt --check
	cd $(RUST_DIR) && $(CARGO) clippy --workspace --all-targets -- -D warnings
	cd $(RUST_DIR) && $(CARGO) test --workspace --locked

archcheck:
	uv run pytest packages/audit

comment-language-check:
	uv run pytest packages/audit/tests/test_comments.py

ci-preflight:
	scripts/ci/doctor.sh preflight
	uv sync --locked --project packages/audit
	node --test scripts/agent-hooks/guard.test.mjs
	$(MAKE) comment-language-check
	uv run pytest packages/audit

ci-rust-quality:
	scripts/ci/doctor.sh rust
	$(MAKE) rust
	scripts/ci/run-rust-quality.sh

ci-integration-server:
	scripts/ci/run-integration-server.sh

dev-check agent-gates: check-changed

AGENT_DIR := packages/agent
AGENT_PYTHON := $(CURDIR)/$(AGENT_DIR)/.venv/bin/python
COMPANION_AGENT_DIR := $(AGENT_DIR)
COMPANION_AGENT_PYTHON := $(AGENT_PYTHON)

companion-agent-check:
	cd $(AGENT_DIR) && uv sync --locked
	cd $(AGENT_DIR) && uv run ruff format --check .
	cd $(AGENT_DIR) && uv run ruff check .
	cd $(AGENT_DIR) && uv run mypy
	cd $(AGENT_DIR) && uv run pytest -q

companion-agent-integration:
	cd $(AGENT_DIR) && uv sync --locked
	cd $(AGENT_DIR) && uv run ruff format --check tests/integration && uv run ruff check tests/integration
	cd $(AGENT_DIR) && uv run mypy
	cd $(RUST_DIR) && MORNLEA_AGENT_PYTHON=$(AGENT_PYTHON) $(CARGO) test --locked -p server --test agent_process

fmt:
	cd $(RUST_DIR) && $(CARGO) fmt

agent-planner:
	./scripts/agents/run-agent.sh planner

godot-build:
	scripts/godot/build-extension.sh --profile debug
	scripts/godot/build-extension.sh --profile release --verify

godot-export-linux:
	scripts/godot/export-linux.sh --verify

godot-check:
	scripts/godot/godot.sh --headless --path apps/mornlea-godot --editor --quit

godot-asset-check:
	scripts/godot/sync-assets.sh --check

godot-project-check:
	scripts/godot/validate-project.sh

godot-smoke:
	scripts/godot/smoke.sh --iterations 100 --isolated

godot-capability-check:
	scripts/godot/capability-check.sh
