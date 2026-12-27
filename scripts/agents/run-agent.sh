#!/usr/bin/env bash
set -euo pipefail

resolve_cli() {
  local n="$1" p
  if command -v "$n" >/dev/null 2>&1; then command -v "$n"; return 0; fi
  for p in "$HOME/.local/bin/$n" "/opt/homebrew/bin/$n" "/usr/local/bin/$n" "/usr/bin/$n"; do
    if [ -x "$p" ]; then echo "$p"; return 0; fi
  done
  return 1
}

ROLE="${1:-}"
TOOL="${AGENT_TOOL:-claude}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PROMPT_FILE="$ROOT/docs/agents/$ROLE-prompt.md"
[ -f "$PROMPT_FILE" ] || PROMPT_FILE="$ROOT/docs/agents/$ROLE.md"

usage() { echo "用法: $(basename "$0") <planner|implementer> [claude|codex]" >&2; exit 2; }

case "$ROLE" in planner|implementer) ;; *) usage ;; esac
[ -f "$PROMPT_FILE" ] || { echo "缺少提示词/角色卡: $PROMPT_FILE" >&2; exit 3; }

PROMPT="$(cat "$PROMPT_FILE")"
cd "$ROOT"

# Use a string instead of an array: macOS bash 3.2 treats empty array expansion as unbound under set -u.
MODEL_ARGS=""
[ -n "${AGENT_MODEL:-}" ] && MODEL_ARGS="--model $AGENT_MODEL"

BYpass=""
if [ "${AGENT_SAFE:-0}" = "1" ]; then
  case "$TOOL" in
    claude) : ;;
    codex) BYpass="--approve-for-me" ;;
  esac
else
  case "$TOOL" in
    claude) BYpass="--dangerously-skip-permissions" ;;
    codex) BYpass="--dangerously-bypass-approvals-and-sandbox" ;;
  esac
fi

if [ "${AGENT_LOOP:-0}" = "1" ]; then
  if [ -z "${AGENT_RESUME:-}" ] && [ -f "$HOME/.mornlea/claims.paused" ]; then
    echo "[run-agent] 已在暂停认领（~/.mornlea/claims.paused）——不启动新实现者循环；删除该文件可恢复" >&2
    exit 0
  fi
  if [ -n "${WORKER_ID:-}" ]; then LIVE_GUARD="$HOME/.mornlea/loop.guard.$WORKER_ID"; else LIVE_GUARD="$HOME/.mornlea/loop.guard"; fi
  mkdir -p "$HOME/.mornlea"
  if [ -f "$LIVE_GUARD" ]; then
    OPID="$(cat "$LIVE_GUARD" 2>/dev/null || echo 0)"
    if [ "${OPID:-0}" -gt 0 ] 2>/dev/null && [ "$OPID" != "$$" ] && kill -0 "$OPID" 2>/dev/null; then
      echo "[run-agent] 链守卫 ${LIVE_GUARD} 已有存活 pid=${OPID}，本会话退出（防双开）" >&2
      exit 0
    fi
  fi
  echo "$$" > "$LIVE_GUARD"
  echo "[run-agent] 已登记链守卫 ${LIVE_GUARD} (pid=$$)"
fi

case "$TOOL" in
  claude)
    CLAUDE_BIN="${CLAUDE_BIN:-$(resolve_cli claude || echo claude)}"
    export CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS="${CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS:-0}"
    if [ "${AGENT_INTERACTIVE:-0}" = "1" ]; then
      exec "$CLAUDE_BIN" "$PROMPT" $MODEL_ARGS $BYpass ${AGENT_EXTRA_ARGS:-}
    fi
    exec "$CLAUDE_BIN" -p "$PROMPT" $MODEL_ARGS $BYpass ${AGENT_EXTRA_ARGS:-}
    ;;
  codex)
    CODEX_BIN="${CODEX_BIN:-$(resolve_cli codex || echo codex)}"
    exec "$CODEX_BIN" exec $BYpass $MODEL_ARGS "$PROMPT" ${AGENT_EXTRA_ARGS:-}
    ;;
  *) usage ;;
esac
