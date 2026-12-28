#!/usr/bin/env bash
# What CI checks, on this machine: fmt, clippy and all tests. Run it before a push.
#
# `cargo test` runs one test program after the other; here several run at once, with clippy beside
# them in a target folder of its own, so that neither waits for the other. Needs python3.
set -euo pipefail
cd "$(dirname "$0")/.."

cores=$(getconf _NPROCESSORS_ONLN)
half=$(((cores + 1) / 2))
logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
failed=0

cargo fmt --all --check

cargo clippy --workspace --all-targets --locked -j "$half" --target-dir target/clippy -- -D warnings \
  >"$logs/clippy" 2>&1 &
clippy=$!

# Number, folder of the crate and program of each test, for xargs. cargo prints compiler errors itself.
if cargo test --workspace --locked --no-run -j "$half" --message-format=json-render-diagnostics >"$logs/build"; then
  python3 - "$logs/build" >"$logs/programs" <<'PY'
import json, os, sys

n = 0
for line in open(sys.argv[1], encoding="utf-8"):
    if not line.startswith("{"):
        continue
    message = json.loads(line)
    if message.get("executable") and message.get("profile", {}).get("test"):
        n += 1
        print(n, os.path.dirname(message["manifest_path"]), message["executable"], sep="\0", end="\0")
PY
  [ -s "$logs/programs" ] || { echo "found no test programs" >&2; exit 1; }

  run() { # run NUMBER FOLDER PROGRAM: like cargo, a test program runs in the folder of its crate
    if ! (cd "$2" && CARGO_MANIFEST_DIR=$2 "$3") >"$logs/test-$1" 2>&1; then
      echo "FAILED: $(basename "$3")"
      cat "$logs/test-$1"
      return 1
    fi
  }
  export -f run
  export logs
  xargs -0 -n 3 -P "$half" bash -c 'run "$@"' _ <"$logs/programs" || failed=1
  cargo test --workspace --locked --doc >"$logs/doc" 2>&1 || { cat "$logs/doc"; failed=1; }
  cat "$logs"/test-* "$logs/doc" | awk '/^test result:/ { p += $4; f += $6; i += $8 }
    END { print p " tests passed, " f " failed, " i " ignored" }'
else
  failed=1
fi

wait "$clippy" || { cat "$logs/clippy"; failed=1; }
[ "$failed" = 0 ] || { echo "checks failed" >&2; exit 1; }
echo "all checks passed"
