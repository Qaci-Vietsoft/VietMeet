#!/usr/bin/env bash
# Local stack for VietMeet development (API, PostgreSQL, LiveKit, Redis, MinIO).
#   scripts/dev.sh up      build and start the stack, wait until the API answers
#   scripts/dev.sh test    run the API integration tests against the running stack
#   scripts/dev.sh logs    follow the API logs
#   scripts/dev.sh down    stop the stack, keep the database volume
#   scripts/dev.sh reset   stop the stack and delete its volumes
# Ports: API_PORT (default 18080) and the other overrides in infra/docker-compose.yml.
# The API runs with development sign-in enabled (VIETMEET_DEV_AUTH=1); never use this stack for real data.
set -euo pipefail
cd "$(dirname "$0")/.."

compose=(docker compose -f infra/docker-compose.yml)
api="http://127.0.0.1:${API_PORT:-18080}"

wait_api() {
  echo "Đang chờ API tại $api ..."
  for _ in $(seq 120); do
    if curl -fs "$api/healthz" >/dev/null; then
      echo "API sẵn sàng: $api"
      return 0
    fi
    sleep 1
  done
  echo "API không phản hồi. Xem: scripts/dev.sh logs" >&2
  "${compose[@]}" logs --tail 50 api-rs >&2 || true
  return 1
}

case "${1:-}" in
  up)
    "${compose[@]}" up -d --build
    wait_api
    ;;
  test)
    wait_api
    VIETMEET_API_URL="$api" cargo test --locked -p vietmeet-client --tests -- --ignored
    ;;
  logs) "${compose[@]}" logs -f api-rs ;;
  down) "${compose[@]}" down ;;
  reset) "${compose[@]}" down -v ;;
  *)
    sed -n '2,9p' "$0" >&2
    exit 2
    ;;
esac
