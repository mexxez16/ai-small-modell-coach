#!/usr/bin/env bash
# Startet Backend (Port 8901) + Frontend (Port 5173).
# Beenden: Strg+C (stoppt beide Prozesse).
set -e
cd "$(dirname "$0")"

if [ ! -x target/debug/coach-api ]; then
  echo "Baue Backend (einmalig) ..."
  cargo build -p coach-api
fi

./target/debug/coach-api &
BACK_PID=$!
trap 'kill $BACK_PID 2>/dev/null || true' EXIT

cd apps/web
npm run dev
