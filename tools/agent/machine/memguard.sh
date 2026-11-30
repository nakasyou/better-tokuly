#!/usr/bin/env bash
# Keeps the machine from running out of memory (which reboots it and kills every agent).
# When available memory drops below the threshold, the largest compiler process is killed:
# the build that owned it fails and is simply run again, which is far cheaper than a reboot.
# Never touches infrastructure, editors or agent processes, nor the Android emulator or the Docker
# VM (QEMU): every agent shares them, and a killed one fails all their runs at once.
#   nohup $TOKULY_DEV_HOME/memguard.sh > $TOKULY_DEV_HOME/logs/memguard.log 2>&1 &
: "${TOKULY_DEV_HOME:=$HOME/tokuly-dev}"
set -u
THRESHOLD_MB=${MEMGUARD_THRESHOLD_MB:-8000}
while sleep 2; do
  available_mb=$(awk '/MemAvailable/ {print int($2/1024)}' /proc/meminfo)
  [ "$available_mb" -ge "$THRESHOLD_MB" ] && continue
  # The largest build process of any kind (rustc, clippy, C/C++ compilers, linkers, Gradle, test
  # browsers), the API crate's compilation last: only one runs at a time (rustc-gate) and killing it
  # only restarts it. Victims under 1 GB are skipped unless memory is nearly gone: killing a 0.2 GB
  # browser every five seconds (11/30) freed nothing and starved the tests while the machine hung.
  proto=$(pgrep -f -- '--crate-name tokuly_proto ' | tr '\n' ' ')
  floor_kb=$(( available_mb < 3000 ? 0 : 1048576 ))
  pick() { ps -eo pid,rss,comm --no-headers --sort=-rss | awk -v skip=" $proto" -v floor="$floor_kb" "$1"' && $2 >= floor { if (index(skip, " " $1 " ") == 0) { print $1; exit } }'; }
  victim=$(pick '$3 ~ /^(rustc|clippy-driver|cc1plus|clang\+\+|clang|mold|ld|java|chrome)$/')
  [ -z "$victim" ] && victim=$(ps -eo pid,rss,comm --no-headers --sort=-rss | awk '$3 == "rustc" {print $1; exit}')
  if [ -n "$victim" ]; then
    echo "$(date '+%F %T') available ${available_mb} MB < ${THRESHOLD_MB} MB: killing $(ps -o comm=,rss= -p "$victim" | awk '{printf "%s (%.1f GB)", $1, $2/1048576}') pid $victim"
    kill -9 "$victim" 2>/dev/null
    sleep 3
  fi
done
