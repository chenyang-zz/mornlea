.DEFAULT_GOAL := help

CARGO ?= rustup run 1.97.1 cargo
export TMPDIR := $(shell cd "$${TMPDIR:-/tmp}" && pwd -P)
export CARGO_TARGET_DIR ?= $(CURDIR)/target
AGENT_DIR := agent
AGENT_PYTHON := $(CURDIR)/$(AGENT_DIR)/.venv/bin/python

.PHONY: help install-hooks check-changed check-layers check-comments check-docs check-source preflight ci-preflight
.PHONY: fmt rust install-rust-cache rust-cache-stats
.PHONY: companion-agent-check companion-agent-integration
.PHONY: godot-build godot-export-linux godot-check godot-asset-check godot-project-check godot-smoke godot-capability-check
.PHONY: ci-rust-quality ci-integration-server

help:
	@printf '%s\n' \
		'Common commands:' \
		'  make install-hooks             Enable staged formatting and whitespace checks' \
		'  make check-changed             Run focused checks for working tree changes' \
		'  make check-layers              Verify Rust crate layer boundaries' \
		'  make check-comments            Check first-party comment language and task IDs' \
		'  make check-docs                Verify local Markdown links' \
		'  make check-source              Check tracked production source length and layout' \
		'  make preflight                 Run local tool, layer, comment, doc, and source checks' \
		'  make ci-preflight              Alias for preflight' \
		'  make fmt                       Format all Rust sources' \
		'  make rust                      Build the pinned Rust workspace in release mode' \
		'  make install-rust-cache        Enable local Rust artifact reuse across Mornlea worktrees' \
		'  make rust-cache-stats          Show shared Rust cache hits and disk usage' \
		'  make companion-agent-check     Run companion agent locked sync, ruff, mypy, and pytest' \
		'  make companion-agent-integration Run offline Rust/Python companion agent process contracts' \
		'  make godot-build               Build the offline Godot desktop GDExtension' \
		'  make godot-export-linux        Export and verify the Linux production catalog' \
		'  make godot-check               Load the Godot project headlessly' \
		'  make godot-asset-check         Verify generated Godot assets match their inputs' \
		'  make godot-project-check       Validate the Godot project structure' \
		'  make godot-smoke               Run 100-iteration isolated Godot headless smoke' \
		'  make godot-capability-check    Validate disabled coarse capability reservations' \
		'  make ci-rust-quality           Run pinned Rust formatting, lint, and crate gates' \
		'  make ci-integration-server     Run companion agent checks and Rust/Python process contracts' \
		'  make help                      Show this help'

install-hooks:
	@set -e; current=$$(git config --get core.hooksPath || :); \
	if [ "$$current" = .githooks ]; then exit 0; fi; \
	if [ -n "$$current" ]; then echo "Existing hooks path: $$current" >&2; exit 1; fi; \
	for hook in "$$(git rev-parse --git-path hooks)"/*; do \
		case "$$hook" in *.sample) continue ;; esac; \
		if [ -f "$$hook" ] && [ -x "$$hook" ]; then echo "Existing hook: $$hook" >&2; exit 1; fi; \
	done; \
	test -x .githooks/pre-commit; git config --local core.hooksPath .githooks

check-changed:
	python3 tools/check_changed.py

check-layers:
	python3 tools/check_layers.py

check-comments:
	python3 tools/check_comments.py

check-docs:
	python3 tools/check_docs.py

check-source:
	python3 tools/check_source.py --all

preflight:
	tools/ci/doctor.sh preflight
	python3 tools/check_layers.py
	python3 tools/check_comments.py
	python3 tools/check_docs.py
	python3 tools/check_source.py --all

ci-preflight: preflight

fmt:
	$(CARGO) fmt

rust:
	$(CARGO) build --locked --release

install-rust-cache:
	tools/rust-cache/rust-cache.sh --install

rust-cache-stats:
	tools/rust-cache/rust-cache.sh --stats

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
	MORNLEA_AGENT_PYTHON=$(AGENT_PYTHON) $(CARGO) test --locked -p server --test agent_process

godot-build:
	tools/godot/build-extension.sh --profile debug
	tools/godot/build-extension.sh --profile release --verify

godot-export-linux:
	tools/godot/export-linux.sh --verify

godot-check:
	tools/godot/godot.sh --headless --path godot --editor --quit

godot-asset-check:
	tools/godot/sync-assets.sh --check

godot-project-check:
	tools/godot/validate-project.sh

godot-smoke:
	tools/godot/smoke.sh --iterations 100 --isolated

godot-capability-check:
	tools/godot/capability-check.sh

ci-rust-quality:
	tools/ci/doctor.sh rust
	$(MAKE) rust
	tools/ci/run-rust-quality.sh

ci-integration-server:
	tools/ci/run-integration-server.sh
