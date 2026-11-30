#!/bin/sh
# Standalone Project Treble launcher for devices without the OneOS app (e.g. Xiaomi Mi A3 / laurel_sprout).
# Stops the Android framework (zygote, system_server, surfaceflinger) and the vendor HWC composer service so iOS
# runs directly on the Linux kernel + Treble vendor HALs with all CPU cores, freed locked RAM, and direct DRM/KMS
# scanout on /dev/dri/card0 (no SurfaceFlinger or oneios-display overhead). `stop` restores HWC and Android cleanly.
#
#   scripts/phone/treble-standalone.sh [--serial SER] start [--cpus N] [--ram SIZE] [--conf FILE] [--table PATH]
#   scripts/phone/treble-standalone.sh [--serial SER] stop
#   scripts/phone/treble-standalone.sh [--serial SER] status
#
# Needs: adb with root (`adb root` or `su`), staged /data/local/tmp/oneios/{image,data,runtime,config/xnuhost.conf}.
# Safety contract (AGENTS.md / oneos/interface.md): never touches /sys/power, never grabs side keys, never reboots,
# and records the stopped HWC service so `stop` restores Android to its previous state.
set -eu

STAGE=/data/local/tmp/oneios
SERIAL=${ANDROID_SERIAL:-}

die() { echo "treble-standalone: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
	case "$1" in
	--serial|-s) SERIAL=${2:?--serial needs a value}; shift 2 ;;
	-h|--help)
		sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
		exit 0
		;;
	*) break ;;
	esac
done

CMD=${1:-}
[ -n "$CMD" ] || die "usage: $0 [--serial SER] start|stop|status [options]"
shift

adb_cmd() {
	if [ -n "$SERIAL" ]; then
		adb -s "$SERIAL" "$@"
	else
		adb "$@"
	fi
}

# Run a root shell snippet on the phone: uses direct root when `adb root` is active, else `su -c`.
# Redirect stdin from /dev/null on the `id -u` probe so `adb shell` does not consume the caller's heredoc.
root_sh() {
	if [ "$(adb_cmd shell id -u < /dev/null | tr -d '\r')" = "0" ]; then
		adb_cmd shell sh -s
	else
		adb_cmd shell "su -c 'sh -s'"
	fi
}

case "$CMD" in
status)
	root_sh <<EOF
echo "=== OneiOS standalone Treble status ==="
ps -A | grep -E "[x]nuhost|[o]neios-display" || echo "xnuhost: stopped"
free -m
grep -E "^(MemAvailable|Mlocked|SwapTotal|SwapFree):" /proc/meminfo || true
if [ -f "$STAGE/config/a64-patch-table.bin" ]; then
	sz=\$(wc -c < "$STAGE/config/a64-patch-table.bin" 2>/dev/null | tr -d ' ' || echo "?")
	echo "a64-patch-table: staged ($STAGE/config/a64-patch-table.bin, \${sz} bytes)"
else
	echo "a64-patch-table: not staged ($STAGE/config/a64-patch-table.bin)"
fi
echo "DRM card0 holders:"
ls -la /proc/*/fd/* 2>/dev/null | grep "/dev/dri/card0" || echo "  (none - DRM master free)"
echo "Android framework / HWC:"
getprop | grep -E "init\.svc\.(surfaceflinger|zygote|.*composer)" || true
EOF
	;;

start)
	CPUS=""
	RAM=""
	CONF="$STAGE/config/xnuhost.conf"
	CONF_EXPLICIT=0
	TABLE=""
	while [ $# -gt 0 ]; do
		case "$1" in
		--cpus) CPUS=${2:?--cpus needs a value}; shift 2 ;;
		--ram) RAM=${2:?--ram needs a value}; shift 2 ;;
		--conf) CONF=${2:?--conf needs a value}; CONF_EXPLICIT=1; shift 2 ;;
		--table) TABLE=${2:?--table needs a value}; shift 2 ;;
		*) die "unknown start option: $1" ;;
		esac
	done

	root_sh <<EOF
set -eu
ncpu="${CPUS}"
ram="${RAM}"
conf="${CONF}"
conf_explicit="${CONF_EXPLICIT}"
table="${TABLE}"

[ -x "$STAGE/runtime/bin/xnuhost" ] || { echo "treble-standalone: missing $STAGE/runtime/bin/xnuhost" >&2; exit 1; }
[ -d "$STAGE/image" ] || { echo "treble-standalone: missing $STAGE/image" >&2; exit 1; }
if [ "\$conf_explicit" = "1" ] && [ ! -f "\$conf" ]; then
	echo "treble-standalone: missing config file \$conf" >&2
	exit 1
fi
if [ -n "\$table" ] && [ ! -f "\$table" ]; then
	echo "treble-standalone: missing a64 table \$table" >&2
	exit 1
fi
mkdir -p "$STAGE/session" "$STAGE/logs" "$STAGE/config"

if pid=\$(cat "$STAGE/session/xnuhost.pid" 2>/dev/null) && [ -n "\$pid" ] && kill -0 "\$pid" 2>/dev/null; then
	echo "treble-standalone: xnuhost already running (pid \$pid); run '$0 stop' first" >&2
	exit 1
fi

# Record any running HWC composer service before stopping Android so 'stop' restores it cleanly.
# Preserve an existing record if HWC was already stopped (idempotent restart).
hwc_svcs=\$(getprop | sed -n 's/^\[init\.svc\.\([^]]*composer[^]]*\)\]: \[running\]/\1/p')
if [ -n "\$hwc_svcs" ]; then
	printf '%s\n' "\$hwc_svcs" > "$STAGE/session/stopped-hwc"
fi

pkill -TERM oneios-display 2>/dev/null || true
pkill -TERM -f OneiOSDisplay 2>/dev/null || true
stop
stop surfaceflinger 2>/dev/null || true
for svc in \$hwc_svcs; do
	stop "\$svc" 2>/dev/null || true
done

# Unlock full CPU clocks (performance governor on every cluster) and disable Qualcomm core_ctl isolation
# (min_cpus = max_cpus), saving previous values so 'stop' restores Android's exact policy.
if [ ! -f "$STAGE/session/saved-cpu-gov" ]; then
	: > "$STAGE/session/saved-cpu-gov"
	for p in /sys/devices/system/cpu/cpufreq/policy*; do
		[ -w "\$p/scaling_governor" ] || continue
		cur=\$(cat "\$p/scaling_governor" 2>/dev/null || true)
		[ -n "\$cur" ] && printf '%s %s\n' "\$p/scaling_governor" "\$cur" >> "$STAGE/session/saved-cpu-gov"
		echo performance > "\$p/scaling_governor" 2>/dev/null || true
	done
fi
if [ ! -f "$STAGE/session/saved-core-ctl" ]; then
	: > "$STAGE/session/saved-core-ctl"
	for c in /sys/devices/system/cpu/cpu*/core_ctl; do
		[ -w "\$c/min_cpus" ] && [ -r "\$c/max_cpus" ] || continue
		cur=\$(cat "\$c/min_cpus" 2>/dev/null || true)
		max=\$(cat "\$c/max_cpus" 2>/dev/null || true)
		[ -n "\$cur" ] && printf '%s %s\n' "\$c/min_cpus" "\$cur" >> "$STAGE/session/saved-core-ctl"
		[ -n "\$max" ] && echo "\$max" > "\$c/min_cpus" 2>/dev/null || true
	done
fi

# Unlock full GPU performance (remove frequency/power-level caps on KGSL), saving previous values for 'stop'.
if [ ! -f "$STAGE/session/saved-gpu" ] && [ -d /sys/class/kgsl/kgsl-3d0 ]; then
	: > "$STAGE/session/saved-gpu"
	for pair in \
		"/sys/class/kgsl/kgsl-3d0/devfreq/governor:performance" \
		"/sys/class/kgsl/kgsl-3d0/min_pwrlevel:0" \
		"/sys/class/kgsl/kgsl-3d0/max_pwrlevel:0"; do
		node=\${pair%%:*}
		want=\${pair#*:}
		[ -w "\$node" ] || continue
		cur=\$(cat "\$node" 2>/dev/null || true)
		[ -n "\$cur" ] && printf '%s %s\n' "\$node" "\$cur" >> "$STAGE/session/saved-gpu"
		echo "\$want" > "\$node" 2>/dev/null || true
	done
fi

# Drop host page cache and compact zram so MemAvailable is maximized before xnuhost computes ram=auto + mlock.
sync 2>/dev/null || true
echo 3 > /proc/sys/vm/drop_caches 2>/dev/null || true
if [ -e /sys/block/zram0/compact ]; then
	echo 1 > /sys/block/zram0/compact 2>/dev/null || true
fi

if [ -z "\$ncpu" ]; then
	ncpu=\$(nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo)
fi

rm -f "$STAGE/session/xnuhost.pid" "$STAGE/session/ready" "$STAGE/logs/xnuhost.log"

set -- \
	--image "$STAGE/image" \
	--data "$STAGE/data" \
	--session "$STAGE/session" \
	--runtime "$STAGE/runtime" \
	--display drm \
	--cpus "\$ncpu" \
	--mode takeover
if [ -n "\$ram" ]; then
	set -- "\$@" --ram "\$ram"
else
	# Standalone mode stops Android + HWC, so 384 MiB session reserve preserves safe return headroom while giving
	# iOS the largest fixed locked RAM step that fits with zero swap.
	set -- "\$@" --set ram-session-reserve=384M
fi
if [ -f "\$conf" ]; then
	set -- "\$@" --config "\$conf"
fi
if [ -n "\$table" ]; then
	set -- "\$@" --set "a64-table=\$table"
fi

nohup "$STAGE/runtime/bin/xnuhost" "\$@" \
	> "$STAGE/logs/xnuhost.log" 2>&1 < /dev/null &

table_note=""
if [ -n "\$table" ]; then
	table_note=" --set a64-table=\$table"
elif [ -f "$STAGE/config/a64-patch-table.bin" ]; then
	table_note=" (auto a64-table: $STAGE/config/a64-patch-table.bin)"
fi
echo "treble-standalone: started xnuhost (--display drm --cpus \$ncpu\${ram:+ --ram \$ram}\$table_note); log at $STAGE/logs/xnuhost.log"
EOF
	;;

stop)
	root_sh <<EOF
set -eu
if pid=\$(cat "$STAGE/session/xnuhost.pid" 2>/dev/null) && [ -n "\$pid" ] && kill -0 "\$pid" 2>/dev/null; then
	kill -TERM "\$pid" 2>/dev/null || true
	echo "treble-standalone: sent SIGTERM to xnuhost (pid \$pid), waiting for graceful exit and DRM release..."
	timeout 12 tail --pid="\$pid" -f /dev/null 2>/dev/null || true
	if kill -0 "\$pid" 2>/dev/null; then
		kill -KILL "\$pid" 2>/dev/null || true
	fi
else
	pkill -TERM xnuhost 2>/dev/null || true
fi
pkill -TERM oneios-display 2>/dev/null || true
pkill -TERM -f OneiOSDisplay 2>/dev/null || true

# Restore saved CPU governors, core_ctl, and GPU power/governor settings.
for saved in "$STAGE/session/saved-cpu-gov" "$STAGE/session/saved-core-ctl" "$STAGE/session/saved-gpu"; do
	if [ -f "\$saved" ]; then
		while IFS=' ' read -r node val; do
			[ -n "\$node" ] && [ -w "\$node" ] && echo "\$val" > "\$node" 2>/dev/null || true
		done < "\$saved"
		rm -f "\$saved"
	fi
done

if [ -f "$STAGE/session/stopped-hwc" ]; then
	while IFS= read -r svc; do
		if [ -n "\$svc" ]; then
			start "\$svc" 2>/dev/null || true
		fi
	done < "$STAGE/session/stopped-hwc"
	rm -f "$STAGE/session/stopped-hwc"
fi
start surfaceflinger 2>/dev/null || true
start
echo "treble-standalone: restored CPU/GPU policy, HWC, and Android framework"
EOF
	;;

*)
	die "unknown command: $CMD (expected start, stop, or status)"
	;;
esac
