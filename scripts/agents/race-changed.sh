#!/usr/bin/env bash
set -euo pipefail

BASE="origin/dev"
DIFF_ONLY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --diff) DIFF_ONLY=1 ;;
    --files) shift; BASE=""; break ;;
    --base) BASE="$2"; shift ;;
    *) echo "usage: race-changed.sh [--diff] [--base <ref> | --files <path>...]" >&2; exit 2 ;;
  esac
  shift
done

if [[ -z "$BASE" ]]; then
  BASE="${MORNLEA_VALIDATION_BASE:-HEAD}"
  for file in "$@"; do
    [[ "$file" == *.go ]] || continue
    [[ -f "$file" ]] || continue
    unformatted=$(gofmt -l "$file")
    if [[ -n "$unformatted" ]]; then
      echo "Run gofmt on $file" >&2
      exit 1
    fi
  done
else
  if ! git rev-parse --verify --quiet "$BASE" >/dev/null; then
    BASE="HEAD"
  fi
  merge_base=$(git merge-base "$BASE" HEAD)
  changes=$(mktemp)
  trap 'rm -f -- "$changes"' EXIT
  inputs=('*.go' 'go.work' 'go.work.sum' '*/go.mod' '*/go.sum')
  git diff --no-renames --name-only -z "$merge_base" -- "${inputs[@]}" > "$changes"
  git ls-files --others --exclude-standard -z -- "${inputs[@]}" >> "$changes"
  while IFS= read -r -d '' file; do
    set -- "$@" "$file"
  done < "$changes"
fi

if [ "$#" -eq 0 ]; then
  echo "无 Go 改动（相对 ${BASE}），无事可测"
  exit 0
fi

# Use the validated host inventory so Darwin-only clients cannot break Linux selection.
workspace_packages="$(scripts/ci/package-inventory.sh --host)"
pkg_map="$(go list -f '{{.Dir}}|{{.ImportPath}}' $workspace_packages)"
packages_for_files() {
  local scope="$1" file
  shift
  for file in "$@"; do
    if [[ "$scope" == production && "$file" == *_test.go ]]; then continue; fi
    case "$file" in
      go.work|go.work.sum)
        printf '%s\n' "$pkg_map" | cut -d'|' -f2 ;;
      */go.mod|*/go.sum)
        printf '%s\n' "$pkg_map" | awk -F'|' -v d="$PWD/${file%/*}/" 'index($1 "/", d) == 1 { print $2 }' ;;
      *.go)
        printf '%s\n' "$pkg_map" | awk -F'|' -v d="$PWD/${file%/*}" '$1 == d { print $2 }' ;;
    esac
  done | sort -u
}
changed_pkgs="$(packages_for_files all "$@")"
production_pkgs="$(packages_for_files production "$@")"

if [ -z "$changed_pkgs" ]; then
  echo "改动只涉及包外的 .go 文件（如 testdata），无包可测"
  exit 0
fi

# 反向依赖闭包：生产导入边传递扩散；测试导入边只作一层直接依赖。图必须
# 覆盖全部 workspace 模块，否则跨模块的反向依赖断链。
imports_graph="$(go list -f '{{.ImportPath}}|{{join .Imports " "}}|{{join .TestImports " "}}|{{join .XTestImports " "}}' $workspace_packages)"
closure="$production_pkgs"
frontier="$production_pkgs"
# 生产边可传递：迭代到不动点（包数有限，最多迭代包总数次）。
while [ -n "$frontier" ]; do
  next=""
  while read -r p; do
    [ -n "$p" ] || continue
    # 找到把 p 列进 .Imports 的包，且尚未入集合的，作为下一层。
    new_dependents="$(printf '%s\n' "$imports_graph" | awk -F'|' -v p="$p" '{
      n = split($2, a, " ")
      for (i = 1; i <= n; i++) if (a[i] == p) print $1
    }')"
    while read -r d; do
      [ -n "$d" ] || continue
      if ! printf '%s\n' "$closure" | grep -Fqx "$d"; then
        closure="$(printf '%s\n%s\n' "$closure" "$d")"
        next="$(printf '%s\n%s\n' "$next" "$d")"
      fi
    done <<< "$new_dependents"
  done <<< "$frontier"
  frontier="$(printf '%s\n' "$next" | sort -u | grep -v '^$' || true)"
done
# 测试边只作一层直接依赖：测试文件 import 了改动包的包，其测试二进制需要重编重跑。
test_dependents="$(printf '%s\n' "$closure" | while read -r p; do
  [ -n "$p" ] || continue
  printf '%s\n' "$imports_graph" | awk -F'|' -v p="$p" '{
    n = split($3, a, " "); for (i = 1; i <= n; i++) if (a[i] == p) print $1
    n = split($4, a, " "); for (i = 1; i <= n; i++) if (a[i] == p) print $1
  }'
done | sort -u)"
closure="$(printf '%s\n' "$changed_pkgs" "$closure" "$test_dependents" | sort -u | grep -v '^$')"
echo "基线 ${BASE}；改动包："
printf '  %s\n' "$changed_pkgs"
echo "反向依赖闭包："
printf '  %s\n' "$closure"

if [ "$DIFF_ONLY" = 1 ]; then
  exit 0
fi

heavy="$(printf '%s\n' "$closure" | grep -E '/(packages/client/cmd/mornlea/app|packages/client/cmd/mornlea/benchmark|packages/server/server)$' || true)"
if [ -n "$heavy" ]; then
  echo "提示：集合含重型包（${heavy}），预计分钟级；仅迭代验证可改用 --diff 后手动加 -short" >&2
fi

links="$(go list -deps -test -f '{{join .CgoLDFLAGS " "}}' $closure)"
if [[ "$links" == *-lmornlea_* ]]; then
  make rust
fi

go test $closure -race -count=1
