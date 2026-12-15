#!/usr/bin/env bash
# Start the local VietMeet stack and open N app instances in one new room.
#   scripts/poc-demo.sh [N]          synthetic picture and tone (no camera or mic)
#   scripts/poc-demo.sh [N] --real   the first instance uses your real camera and mic. It waits at
#                                    pre-join; the others join muted so no test tone is heard.
# Ctrl+C closes the instances. The stack keeps running; stop it with
#   docker compose -f infra/docker-compose.yml down
set -euo pipefail
cd "$(dirname "$0")/.."

count=3
real=0
for arg in "$@"; do
  case "$arg" in
    --real) real=1 ;;
    [1-9]) count=$arg ;;
    *) echo "usage: $0 [1-9] [--real]" >&2; exit 2 ;;
  esac
done

# Linux build dependencies installed in user space, if present (see docs/poc.md).
# shellcheck disable=SC1091
if [ -f .toolchain/env.sh ]; then . .toolchain/env.sh; fi

api="http://127.0.0.1:${API_PORT:-18080}"
docker compose -f infra/docker-compose.yml up -d --build
echo "Đang chờ API tại $api ..."
code=""
for _ in $(seq 60); do
  code=$(curl -fs -XPOST "$api/api/v1/meetings" | sed -n 's/.*"code":"\([^"]*\)".*/\1/p') && [ -n "$code" ] && break
  sleep 1
done
[ -n "$code" ] || { echo "API không phản hồi. Xem: docker compose -f infra/docker-compose.yml logs api-rs" >&2; exit 1; }

cargo build --release --locked -p desktop

names=("Nguyễn Văn An" "Trần Thị Bích Ngọc" "Lê Hoàng Phương Uyên" "Phạm Ánh Tuyết")
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT
for i in $(seq 1 "$count"); do
  synthetic=1
  autojoin=1
  muted=0
  data="$i"
  if [ "$real" = 1 ]; then
    # Separate settings, so "muted" is not carried over to the synthetic-only demo.
    data="real-$i"
    if [ "$i" = 1 ]; then
      synthetic=0
      autojoin=prejoin
    else
      muted=1
    fi
  fi
  VIETMEET_API_URL="$api" \
  VIETMEET_DATA_DIR="$PWD/target/poc-demo/$data" \
  VIETMEET_NAME="${names[$(((i - 1) % ${#names[@]}))]}" \
  VIETMEET_ROOM="$code" \
  VIETMEET_AUTOJOIN="$autojoin" \
  VIETMEET_MIC_OFF="$muted" \
  VIETMEET_SYNTHETIC_MEDIA="$synthetic" \
    target/release/desktop &
  pids+=("$!")
done
echo "Mã phòng: $code — đã mở $count cửa sổ. Nhấn Ctrl+C để đóng."
if [ "$real" = 1 ]; then
  echo "Cửa sổ đầu tiên đang chờ ở màn hình chuẩn bị: chọn camera, mic rồi bấm Tham gia."
fi
wait
