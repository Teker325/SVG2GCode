#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$ROOT"

PY=""
for cand in "${SVG2GCODE_PYTHON:-}" "$ROOT/.venv/bin/python3" "$ROOT/.venv/bin/python"; do
  if [[ -n "$cand" && -x "$cand" ]]; then
    PY="$cand"
    break
  fi
done
if [[ -z "$PY" ]]; then
  PY="$(command -v python3 || command -v python)"
fi

export PYTHONIOENCODING="utf-8"
exec "$PY" "$ROOT/run.py" "$@"
