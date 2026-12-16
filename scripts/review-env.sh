#!/usr/bin/env bash
# Review environment: Compose stack plus two desktop windows signed in as two dev users.
#   scripts/review-env.sh        start the stack and open the windows "An" and "Bình"
#   scripts/review-env.sh down   close the windows and stop the stack
# The windows run detached (systemd user units on Linux, nohup elsewhere), so closing the terminal keeps them open.
# VIETMEET_DESKTOP_BIN=<path> uses a ready-built desktop binary instead of building one.
# Each window has its own data dir under ${REVIEW_DIR:-$HOME/.cache/vietmeet-review}. Dev sign-in only; never real data.
set -euo pipefail
cd "$(dirname "$0")/.."

root="$PWD"
dir="${REVIEW_DIR:-$HOME/.cache/vietmeet-review}"
api="http://127.0.0.1:${API_PORT:-18080}"
users=("An:an@vietmeet.local" "Bình:binh@vietmeet.local")
unit_prefix=vietmeet-review
use_systemd() { command -v systemd-run >/dev/null && systemctl --user show-environment >/dev/null 2>&1; }

stop_windows() {
  local i
  for i in "${!users[@]}"; do
    if use_systemd; then
      systemctl --user stop "$unit_prefix-$i.service" 2>/dev/null || true
    fi
    if [ -f "$dir/$i.pid" ]; then
      kill "$(cat "$dir/$i.pid")" 2>/dev/null || true
      rm -f "$dir/$i.pid"
    fi
  done
}

case "${1:-up}" in
  up)
    mkdir -p "$dir"
    scripts/dev.sh up
    bin="${VIETMEET_DESKTOP_BIN:-$root/target/debug/desktop}"
    if [ -z "${VIETMEET_DESKTOP_BIN:-}" ]; then cargo build --locked -p desktop; fi
    stop_windows
    for i in "${!users[@]}"; do
      name="${users[$i]%%:*}"
      email="${users[$i]#*:}"
      data="$dir/data-$i"
      mkdir -p "$data"
      env_args=(
        "VIETMEET_API_URL=$api" "VIETMEET_DATA_DIR=$data"
        "VIETMEET_NAME=$name" "VIETMEET_EMAIL=$email"
      )
      if use_systemd; then
        # Keep the graphical session variables so the window can open.
        pass=()
        for v in DISPLAY WAYLAND_DISPLAY XAUTHORITY XDG_RUNTIME_DIR XDG_SESSION_TYPE; do
          [ -n "${!v:-}" ] && pass+=("--setenv=$v=${!v}")
        done
        systemd-run --user --quiet --collect --unit "$unit_prefix-$i" \
          "${pass[@]}" "${env_args[@]/#/--setenv=}" "$bin"
      else
        env "${env_args[@]}" nohup "$bin" >"$dir/$i.log" 2>&1 &
        echo $! >"$dir/$i.pid"
      fi
      echo "Đã mở cửa sổ: $name <$email> (dữ liệu: $data)"
    done
    echo "Trong mỗi cửa sổ bấm đăng nhập (tên và email đã điền sẵn). Tắt: scripts/review-env.sh down"
    ;;
  down)
    stop_windows
    scripts/dev.sh down
    ;;
  *)
    sed -n '2,5p' "$0" >&2
    exit 2
    ;;
esac
