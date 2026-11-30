#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 || -z "$1" ]]; then
  echo "Usage: $0 <booted-ios-simulator-udid> [--env KEY=VALUE ...]" >&2
  exit 2
fi

udid=$1
shift
maestro_args=()

while [[ $# -gt 0 ]]; do
  if [[ "$1" != "--env" || $# -lt 2 ]]; then
    echo "Only --env KEY=VALUE arguments are allowed after the simulator UDID." >&2
    exit 2
  fi
  shift

  env_arg=$1
  env_key=${env_arg%%=*}
  if [[ "$env_arg" != *=* || ! "$env_key" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
    echo "Expected --env KEY=VALUE after the simulator UDID." >&2
    exit 2
  fi
  maestro_args+=(--env "$env_arg")
  shift
done

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
repo_root=$(cd "$script_dir/../../../.." && pwd)
cd "$repo_root"

devices_json=$(xcrun simctl list devices booted --json)
if ! python3 -c '
import json
import sys

udid = sys.argv[1]
devices = json.load(sys.stdin).get("devices", {})
booted_ios = {
    device.get("udid")
    for runtime, runtime_devices in devices.items()
    if runtime.startswith("com.apple.CoreSimulator.SimRuntime.iOS-")
    for device in runtime_devices
    if device.get("state") == "Booted"
}
if udid not in booted_ios:
    sys.exit("UDID is not a booted iOS Simulator.")
' "$udid" <<<"$devices_json"; then
  echo "Refusing to run the MiniApp geolocation flow outside a booted iOS Simulator." >&2
  exit 2
fi

exec maestro test --device="$udid" apps/mobile/maestro/flows/miniapp-geolocation.yaml "${maestro_args[@]}"
