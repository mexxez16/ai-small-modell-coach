#!/usr/bin/env bash
# Startet Backend (Port 8951) + Frontend (Port 5173, proxy auf 8951).
# Beenden: Strg+C (stoppt beide Prozesse).
set -e
cd "$(dirname "$0")"

if [ ! -x target/debug/coach-api ]; then
  echo "Baue Backend (einmalig) ..."
  cargo build -p coach-api
fi

COACH_PORT=8951 ./target/debug/coach-api &
BACK_PID=$!
trap 'kill $BACK_PID 2>/dev/null || true' EXIT

cd apps/web
COACH_PORT=8951 npm run dev -- --port 5173 --strictPort
