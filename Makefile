.DEFAULT_GOAL := help

CARGO ?= rustup run 1.97.1 cargo
export TMPDIR := $(shell cd "$${TMPDIR:-/tmp}" && pwd -P)
export CARGO_TARGET_DIR ?= $(CURDIR)/target
AGENT_DIR := agent
AGENT_PYTHON := $(CURDIR)/$(AGENT_DIR)/.venv/bin/python
SERVER_WORLD ?= worlds/rust-local
SERVER_LISTEN ?= 127.0.0.1:25565
SERVER_CONFIG ?=
SERVER_ARGS ?=
CLIENT_SERVER ?= $(SERVER_LISTEN)
CLIENT_ARGS ?=
AGENT_CONFIG ?= $(CURDIR)/config.yaml
GODOT_FETCH_ARGS ?=
CLIENT_PREPARE_FN = ensure_client_ready() { \
	if [ -n "$${MORNLEA_GODOT_PROJECT_ROOT:-}" ]; then return 0; fi; \
	case "$$(uname -s):$$(uname -m)" in \
		Darwin:*) _lib="godot/addons/mornlea_bridge/bin/macos-universal/release/libmornlea_godot.dylib" ;; \
		Linux:x86_64) _lib="godot/addons/mornlea_bridge/bin/linux-x86_64/debug/libmornlea_godot.so" ;; \
		*) return 0 ;; \
	esac; \
	if [ ! -f "$$_lib" ] || [ ! -f godot/.godot/extension_list.cfg ] || \
		! grep -Fqx 'res://addons/mornlea_bridge/mornlea_bridge.gdextension' godot/.godot/extension_list.cfg; then \
		tools/godot/build-extension.sh --profile debug && \
		tools/godot/build-extension.sh --profile release --verify; \
	fi; \
}
CLIENT_LAUNCH_FN = launch_client() { \
	_server="$$1"; \
	set --; \
	if [ -n "$$_server" ]; then set -- "--mornlea-rust-server=$$_server"; fi; \
	if [ -n "$(CLIENT_ARGS)" ]; then set -- $${1+"$$@"} $(CLIENT_ARGS); fi; \
	if [ "$${1+set}" = set ]; then set -- -- "$$@"; fi; \
	case "$$(uname -s):$$(uname -m)" in \
		Darwin:arm64) tools/godot/macos-cpu.sh $${1+"$$@"} ;; \
		Linux:*) env LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe tools/godot/godot.sh --path godot $${1+"$$@"} ;; \
		*) tools/godot/godot.sh --path godot $${1+"$$@"} ;; \
	esac; \
}

.PHONY: help install-hooks check-changed check-layers check-comments check-docs check-source preflight ci-preflight
.PHONY: fmt rust run server client client-offline install-rust-cache rust-cache-stats
.PHONY: companion-agent companion-agent-check companion-agent-integration
.PHONY: godot-fetch godot-editor godot-build godot-export-linux godot-check godot-asset-sync godot-asset-check godot-project-check godot-smoke godot-capability-check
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
		'  make run                       Start the local server and Godot client together' \
		'  make server                    Run the authoritative Rust server on loopback' \
		'  make client                    Launch the Godot desktop client with CPU rendering' \
		'  make client-offline            Launch the Godot desktop client into the offline overlay' \
		'  make install-rust-cache        Enable local Rust artifact reuse across Mornlea worktrees' \
		'  make rust-cache-stats          Show shared Rust cache hits and disk usage' \
		'  make companion-agent           Run the optional Python companion agent service' \
		'  make companion-agent-check     Run companion agent locked sync, ruff, mypy, and pytest' \
		'  make companion-agent-integration Run offline Rust/Python companion agent process contracts' \
		'  make godot-fetch               Download and materialize pinned Godot 4.8 locally' \
		'  make godot-editor              Open the Godot project in the pinned editor' \
		'  make godot-build               Build the offline Godot desktop GDExtension' \
		'  make godot-export-linux        Export and verify the Linux production catalog' \
		'  make godot-check               Load the Godot project headlessly' \
		'  make godot-asset-sync          Materialize generated Godot assets from their inputs' \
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

run:
	$(CARGO) build --locked -p server --bin mornlea-server
	@set -eu; \
	$(CLIENT_PREPARE_FN); \
	ensure_client_ready; \
	server_pid=""; \
	log_file="$$(mktemp "$${TMPDIR:-/tmp}/mornlea-run-server.XXXXXX")"; \
	cleanup() { \
		status=$$?; \
		trap - EXIT INT TERM; \
		if [ -n "$$server_pid" ] && kill -0 "$$server_pid" 2>/dev/null; then \
			kill -TERM "$$server_pid" 2>/dev/null || true; \
			i=0; \
			while [ "$$i" -lt 100 ] && kill -0 "$$server_pid" 2>/dev/null; do \
				sleep 0.1; \
				i=$$((i + 1)); \
			done; \
			if kill -0 "$$server_pid" 2>/dev/null; then \
				kill -KILL "$$server_pid" 2>/dev/null || true; \
			fi; \
			wait "$$server_pid" 2>/dev/null || true; \
		fi; \
		rm -f "$$log_file"; \
		exit "$$status"; \
	}; \
	trap cleanup EXIT INT TERM; \
	set -- --serve --world "$(SERVER_WORLD)" --listen "$(SERVER_LISTEN)"; \
	if [ -n "$(SERVER_CONFIG)" ]; then \
		set -- "$$@" --config "$(SERVER_CONFIG)"; \
	fi; \
	if [ -n "$(SERVER_ARGS)" ]; then \
		set -- "$$@" $(SERVER_ARGS); \
	fi; \
	"$(CARGO_TARGET_DIR)/debug/mornlea-server" "$$@" >"$$log_file" 2>&1 & \
	server_pid=$$!; \
	ready_line=""; \
	i=0; \
	while [ "$$i" -lt 300 ]; do \
		ready_line="$$(grep -m 1 '^mornlea-server serve ready ' "$$log_file" 2>/dev/null || true)"; \
		if [ -n "$$ready_line" ]; then \
			break; \
		fi; \
		if ! kill -0 "$$server_pid" 2>/dev/null; then \
			cat "$$log_file" >&2; \
			printf 'Server exited before becoming ready.\n' >&2; \
			exit 1; \
		fi; \
		sleep 0.1; \
		i=$$((i + 1)); \
	done; \
	if [ -z "$$ready_line" ]; then \
		cat "$$log_file" >&2; \
		printf 'Timed out waiting for mornlea-server to become ready.\n' >&2; \
		exit 1; \
	fi; \
	printf '%s\n' "$$ready_line"; \
	listen_addr="$${ready_line##* listen=}"; \
	$(CLIENT_LAUNCH_FN); \
	rc=0; \
	launch_client "$$listen_addr" || rc=$$?; \
	exit "$$rc"

server:
	@set -eu; \
	set -- --serve --world "$(SERVER_WORLD)" --listen "$(SERVER_LISTEN)"; \
	if [ -n "$(SERVER_CONFIG)" ]; then \
		set -- "$$@" --config "$(SERVER_CONFIG)"; \
	fi; \
	if [ -n "$(SERVER_ARGS)" ]; then \
		set -- "$$@" $(SERVER_ARGS); \
	fi; \
	exec $(CARGO) run --locked -p server --bin mornlea-server -- "$$@"

client:
	@set -eu; \
	$(CLIENT_PREPARE_FN); \
	$(CLIENT_LAUNCH_FN); \
	ensure_client_ready; \
	launch_client "$(CLIENT_SERVER)"

client-offline:
	@set -eu; \
	$(CLIENT_PREPARE_FN); \
	$(CLIENT_LAUNCH_FN); \
	ensure_client_ready; \
	launch_client ""

install-rust-cache:
	tools/rust-cache/rust-cache.sh --install

rust-cache-stats:
	tools/rust-cache/rust-cache.sh --stats

companion-agent:
	@set -eu; \
	case "$(AGENT_CONFIG)" in \
		/*) cfg="$(AGENT_CONFIG)" ;; \
		*) cfg="$(CURDIR)/$(AGENT_CONFIG)" ;; \
	esac; \
	if [ ! -f "$$cfg" ]; then \
		printf 'Missing companion agent config: %s (copy config.example.yaml first)\n' "$$cfg" >&2; \
		exit 1; \
	fi; \
	cd $(AGENT_DIR) && uv sync --locked && exec uv run --locked mornlea-agent serve --config "$$cfg"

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

godot-fetch:
	tools/godot/fetch.sh $(GODOT_FETCH_ARGS)

godot-editor:
	tools/godot/godot.sh --path godot --editor

godot-build:
	tools/godot/build-extension.sh --profile debug
	tools/godot/build-extension.sh --profile release --verify

godot-export-linux:
	tools/godot/export-linux.sh --verify

godot-check:
	tools/godot/godot.sh --headless --path godot --editor --quit

godot-asset-sync:
	tools/godot/sync-assets.sh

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
