#!/usr/bin/env bash
# Enforces docs/TEST_SNAPSHOTS.md: no disposable snapshots are tracked and every
# kept golden file is listed with its purpose.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"
status=0

tracked=$(git ls-files | grep -E '(^|/)(test_snapshots|testsnapshot|testsnapshots)/|\.snap$' || true)
if [ -n "$tracked" ]; then
  echo "Disposable test snapshots are tracked (see docs/TEST_SNAPSHOTS.md):"
  echo "$tracked"
  status=1
fi

while IFS= read -r file; do
  [ -z "$file" ] && continue
  if ! grep -qF "$file" docs/TEST_SNAPSHOTS.md; then
    echo "Golden file not listed in docs/TEST_SNAPSHOTS.md: $file"
    status=1
  fi
done < <(git ls-files tests/golden)

exit "$status"
