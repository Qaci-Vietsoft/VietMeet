#!/usr/bin/env bash
# Local stack for VietMeet development (API, PostgreSQL, LiveKit, Redis, MinIO).
#   scripts/dev.sh up      build and start the stack, wait until the API answers
#   scripts/dev.sh test    run the API integration tests against the running stack
#   scripts/dev.sh logs    follow the API logs
#   scripts/dev.sh down    stop the stack, keep the database volume
#   scripts/dev.sh reset   stop the stack and delete its volumes
# Ports: API_PORT (default 18080), API_NODEV_PORT (default 18081, API with dev sign-in off), API_GATED_PORT (default 18082, API whose dev sign-in needs an invite code) and the other overrides in infra/docker-compose.yml.
# The API runs with development sign-in enabled (VIETMEET_DEV_AUTH=1); never use this stack for real data.
set -euo pipefail
cd "$(dirname "$0")/.."

compose=(docker compose -f infra/docker-compose.yml)
api="http://127.0.0.1:${API_PORT:-18080}"
api_nodev="http://127.0.0.1:${API_NODEV_PORT:-18081}"
api_gated="http://127.0.0.1:${API_GATED_PORT:-18082}"
api_files_caps="http://127.0.0.1:${API_FILES_CAPS_PORT:-18083}"
export VIETMEET_LIVEKIT_URL="http://127.0.0.1:${LIVEKIT_PORT:-17880}"

wait_url() {
  echo "Đang chờ API tại $1 ..."
  for _ in $(seq 120); do
    if curl -fs "$1/healthz" >/dev/null; then
      echo "API sẵn sàng: $1"
      return 0
    fi
    sleep 1
  done
  echo "API không phản hồi. Xem: scripts/dev.sh logs" >&2
  "${compose[@]}" logs --tail 50 api-rs api-rs-prod api-rs-gated api-rs-files-caps >&2 || true
  return 1
}
wait_api() { wait_url "$api" && wait_url "$api_nodev" && wait_url "$api_gated"; }

case "${1:-}" in
  up)
    "${compose[@]}" up -d --build
    wait_api
    ;;
  test)
    wait_api
    # Storage accounting cases need a clean database and bucket, including monthly operation counters.
    reset_files_caps() {
      "${compose[@]}" stop api-rs-files-caps postgres-files-caps minio-files-caps
      "${compose[@]}" up -d api-rs-files-caps
      wait_url "$api_files_caps"
    }
    for case in file_over_the_limit per_user global rate_limit; do
      reset_files_caps
      VIETMEET_API_URL="$api_files_caps" cargo test --locked -p vietmeet-client --test scenario -- --ignored "caps_enforced_$case"
    done
    reset_files_caps
    VIETMEET_API_URL="$api_files_caps" cargo test --locked -p vietmeet-client --test v1_files -- --ignored caps_enforced
    # "Development mode off" needs an API started with VIETMEET_DEV_AUTH=0 (second instance), the rest use the dev API.
    # "gated_" tests need the instance that requires an invite code (the code is in infra/docker-compose.yml).
    nodev_tests=(development_mode_off)
    skip=(--skip gated_ --skip caps_enforced); for t in "${nodev_tests[@]}"; do skip+=(--skip "$t"); done
    VIETMEET_API_URL="$api" VIETMEET_MINIO_TEST_PORT="${MINIO_PORT:-19000}" cargo test --locked -p vietmeet-client --tests -- --ignored "${skip[@]}"
    VIETMEET_API_URL="$api_gated" VIETMEET_INVITE_CODE=compose-test-invite cargo test --locked -p vietmeet-client --tests -- --ignored gated_
    VIETMEET_API_URL="$api_nodev" cargo test --locked -p vietmeet-client --tests -- --ignored "${nodev_tests[@]}"
    ;;
  logs) "${compose[@]}" logs -f api-rs api-rs-prod api-rs-gated ;;
  down) "${compose[@]}" down ;;
  reset) "${compose[@]}" down -v ;;
  *)
    sed -n '2,9p' "$0" >&2
    exit 2
    ;;
esac
