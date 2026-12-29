# Source this for a private niri inside a headless Sway. Nothing here touches
# the running desktop: sockets live in their own runtime directory.
#   outer CMD...  runs on Sway, where keys are injected as if by hardware
#   inner CMD...  runs on the nested niri, where apps and the daemon live
# With SOFTWARE=1 no graphics card is needed.
[ -z "$SOFTWARE" ] || export LIBGL_ALWAYS_SOFTWARE=1 WLR_RENDERER=pixman GSK_RENDERER=cairo \
  LIBGL_DRIVERS_PATH="$KAMMIL_MESA/lib/dri" GBM_BACKENDS_PATH="$KAMMIL_MESA/lib/gbm" \
  __EGL_VENDOR_LIBRARY_FILENAMES="$KAMMIL_MESA/share/glvnd/egl_vendor.d/50_mesa.json"
[ -d "$XDG_RUNTIME_DIR" ] || export XDG_RUNTIME_DIR=$(mktemp -d)
bin=${KAMMIL_BIN:-$PWD/target/debug}
work=$(mktemp -d)
rt=$(mktemp -d "$XDG_RUNTIME_DIR/ct.XXXXXX")
pids=()
mkdir -p "$work/home"
# Every program of this desktop, and nothing else, has its runtime directory.
ours() { grep -lsz "^XDG_RUNTIME_DIR=$rt$" /proc/[0-9]*/environ | cut -d/ -f3; }
cleanup() {
  kill $(ours) 2>/dev/null
  sleep 0.3
  kill -9 $(ours) 2>/dev/null
  wait 2>/dev/null
  rm -rf -- "$rt" "$work"
}
trap cleanup EXIT

wait_for() { # SECONDS COMMAND...
  local end=$((SECONDS + $1)); shift
  until "$@" >/dev/null 2>&1; do
    [ $SECONDS -lt $end ] || { echo "timed out: $*" >&2; return 1; }
    sleep 0.05
  done
}
clean() { env -u DISPLAY -u NIRI_SOCKET -u SWAYSOCK -u DBUS_SESSION_BUS_ADDRESS -u GTK_IM_MODULE \
  -u XDG_STATE_HOME XDG_RUNTIME_DIR="$rt" HOME="$work/home" XDG_CONFIG_HOME="$work/home/.config" \
  XDG_DATA_HOME="$work/home/.local/share" XDG_CACHE_HOME="$work/home/.cache" "$@"; }
outer() { clean WAYLAND_DISPLAY="$outer_display" "$@"; }
inner() { clean WAYLAND_DISPLAY="$inner_display" NIRI_SOCKET="$niri_socket" "$@"; }

cat > "$work/sway" <<'C'
output HEADLESS-1 resolution 1280x800
default_border none
C
cat > "$work/niri.kdl" <<C
input { keyboard { xkb { layout "us,ara"; }; repeat-delay 300; repeat-rate 50; }; }
layout { default-column-width { proportion 1.0; }; }
prefer-no-csd
hotkey-overlay { skip-at-startup; }
binds { Alt+T { spawn "touch" "$work/bind"; }; Alt+L { switch-layout "next"; }; }
C

clean env -u WAYLAND_DISPLAY WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
  sway --unsupported-gpu -c "$work/sway" > "$work/sway.log" 2>&1 & pids+=($!)
wait_for 10 sh -c "ls $rt/wayland-1" || { tail "$work/sway.log"; exit 1; }
outer_display=wayland-1
outer niri -c "$work/niri.kdl" > "$work/niri.log" 2>&1 & pids+=($!)
wait_for 10 sh -c "ls $rt/niri.*.sock" || { tail "$work/niri.log"; exit 1; }
niri_socket=$(echo "$rt"/niri.*.sock)
inner_display=$(basename "$niri_socket" | cut -d. -f2)
