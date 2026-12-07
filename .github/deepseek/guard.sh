#!/usr/bin/env bash
# Rejects an agent change that touches protected paths or weakens the test suite.
# Runs in the publish job on a fresh checkout of the base commit with the patch applied to the
# index (no agent code runs there). Usage: guard.sh <base-sha>
set -euo pipefail
base="$1"
fail=0
reject() {
  echo "REJECTED: $*"
  fail=1
}

changed="$(git diff --cached --name-only "$base")"
if [ -z "$changed" ]; then
  reject "the change is empty"
fi

while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$f" in
    .github/* | LICENSE* | CLAUDE.md | AGENTS.md | docs/agent/README.md | docs/agent/PAUSED | \
      src-tauri/tauri.conf.json | src-tauri/capabilities/* | packaging/* | e2e/*)
      reject "protected path changed: $f"
      ;;
  esac
done <<<"$changed"

# Size cap (lock files excluded).
excludes=(. ':(exclude)Cargo.lock' ':(exclude)package-lock.json')
lines="$(git diff --cached --numstat "$base" -- "${excludes[@]}" | awk '{a+=$1; d+=$2} END {print a+d+0}')"
if [ "$lines" -gt 4000 ]; then
  reject "diff too large: $lines changed lines (cap 4000)"
fi

# Binary files: what git itself calls binary, any NUL byte, and media or build-output extensions.
if git diff --cached --numstat "$base" -- "${excludes[@]}" | grep -E '^-\s+-\s' >/dev/null; then
  reject "binary file added or changed"
fi
while IFS= read -r f; do
  [ -z "$f" ] && continue
  case "$f" in
    *.png | *.jpg | *.jpeg | *.gif | *.webp | *.ico | *.icns | *.mkv | *.mp4 | *.mp3 | *.flac | \
      *.wasm | *.zip | *.gz | *.so | *.dll | *.exe | *.db | *.sqlite)
      reject "binary file added or changed: $f"
      continue
      ;;
  esac
  if git show ":$f" | LC_ALL=C grep -qaP '\x00'; then
    reject "file with NUL bytes added or changed: $f"
  fi
done < <(git diff --cached --name-only --diff-filter=AM "$base")

# Rust tests (#[test], #[tokio::test], ...) and frontend tests (it/test in *.test.ts(x)).
rust_tests='^\s*#\[([a-z_]+::)?test(\(.*\))?\]'
ts_tests='^\s*(it|test)(\.each\(.*\))?\('
# count PATTERN (--cached | REV) PATHSPEC...
count() {
  local pattern="$1" where="$2"
  shift 2
  if [ "$where" = --cached ]; then
    { git grep --cached -h -E -e "$pattern" -- "$@" || true; } | wc -l
  else
    { git grep -h -E -e "$pattern" "$where" -- "$@" || true; } | wc -l
  fi
}
rust_before="$(count "$rust_tests" "$base" '*.rs')"
rust_after="$(count "$rust_tests" --cached '*.rs')"
ts_before="$(count "$ts_tests" "$base" '*.test.ts' '*.test.tsx')"
ts_after="$(count "$ts_tests" --cached '*.test.ts' '*.test.tsx')"
if [ "$rust_after" -lt "$rust_before" ]; then
  reject "number of Rust tests dropped from $rust_before to $rust_after"
fi
if [ "$ts_after" -lt "$ts_before" ]; then
  reject "number of frontend tests dropped from $ts_before to $ts_after"
fi

added="$(git diff --cached "$base" -- '*.rs' '*.ts' '*.tsx' | grep -E '^\+' | grep -vE '^\+\+\+' || true)"
if grep -E '#\[ignore' <<<"$added" >/dev/null; then
  reject "#[ignore] added"
fi
if grep -E '\b(it|test|describe)\.(skip|only|todo)\b|\b(xit|xdescribe|fit|fdescribe)\(' <<<"$added" >/dev/null; then
  reject "a skipped, focused or todo frontend test added"
fi
if grep -E '\b(todo|unimplemented)!\(' <<<"$added" >/dev/null; then
  reject "todo!() or unimplemented!() added"
fi

if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "guard: ok ($lines changed lines, Rust tests $rust_before -> $rust_after, frontend tests $ts_before -> $ts_after)"
