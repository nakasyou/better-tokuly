#!/usr/bin/env bash
# Installs what tools/agent/android.sh needs into $TOKULY_DEV_HOME (survives container recreates):
# a JDK 17, the Android SDK with the emulator and the CI's system image (API 34, google_apis, x86_64),
# the AVDs `tokuly` (Pixel 6) and `tokuly-small` (320x640 mdpi, for `android.sh small`) and Maestro. Needs /dev/kvm to be useful.
: "${TOKULY_DEV_HOME:=$HOME/tokuly-dev}"
set -euo pipefail
D=${TOKULY_DEV_HOME:-$HOME/tokuly-dev}
mkdir -p "$D/jdk" "$D/android/cmdline-tools" "$D/android/avd"
if [ ! -x "$D/jdk/current/bin/javac" ]; then
  curl -fsSL -o "$D/jdk/jdk.tgz" "https://api.adoptium.net/v3/binary/latest/17/ga/linux/x64/jdk/hotspot/normal/eclipse"
  tar xzf "$D/jdk/jdk.tgz" -C "$D/jdk" && rm "$D/jdk/jdk.tgz"
  ln -sfn "$(ls -d "$D"/jdk/jdk-17* | head -1)" "$D/jdk/current"
fi
export JAVA_HOME=$D/jdk/current ANDROID_HOME=$D/android ANDROID_AVD_HOME=$D/android/avd
if [ ! -x "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" ]; then
  curl -fsSL -o /tmp/clt.zip https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip
  unzip -q /tmp/clt.zip -d /tmp/clt && mv /tmp/clt/cmdline-tools "$ANDROID_HOME/cmdline-tools/latest" && rm -rf /tmp/clt /tmp/clt.zip
fi
sm=$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager
yes | "$sm" --licenses >/dev/null || true
"$sm" --install platform-tools emulator "system-images;android-34;google_apis;x86_64" >/dev/null
echo no | "$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager" create avd -n tokuly \
  -k "system-images;android-34;google_apis;x86_64" -d pixel_6 --force >/dev/null
echo no | "$ANDROID_HOME/cmdline-tools/latest/bin/avdmanager" create avd -n tokuly-small \
  -k "system-images;android-34;google_apis;x86_64" --force >/dev/null
c=$ANDROID_AVD_HOME/tokuly-small.avd/config.ini
sed -i '/^hw\.\(lcd\.width\|lcd\.height\|lcd\.density\|ramSize\)=/d' "$c"
printf 'hw.lcd.width=320\nhw.lcd.height=640\nhw.lcd.density=160\nhw.ramSize=1536M\n' >>"$c"
[ -x "$HOME/.maestro/bin/maestro" ] || curl -fsSL https://get.maestro.mobile.dev | bash
# Agents share one emulator: adb and maestro are wrapped so that installs and Maestro runs wait
# for its lock wherever they are called from (an APK installed over another agent's run during
# its screenshots, 11/30). The real programs stay next to them as `<name>.real`; rerun after an
# SDK or Maestro update replaced one.
for program in "$ANDROID_HOME/platform-tools/adb" "$HOME/.maestro/bin/maestro"; do
  # A real program there (a first run, or an update put a new one in place) becomes `.real`;
  # a wrapper (of this version or an older one) never does. Then the current wrapper goes in.
  if [ -e "$program" ] && ! grep -q TOKULY_EMULATOR_LOCK "$program"; then mv -f "$program" "$program.real"; fi
  cmp -s "$program" "$(dirname "$0")/emulator-lock" || { cp "$(dirname "$0")/emulator-lock" "$program" && chmod +x "$program"; }
done
echo "ready: $(dirname "$0")/../android.sh start"

# Local Android builds share 16 cores with every agent's Rust build: one ABI (the emulator's) and
# four Gradle workers. Unbounded, one release build ran 36 clang++ at once and the machine hung (11/30).
mkdir -p "$HOME/.gradle"
for kv in "reactNativeArchitectures=x86_64" "org.gradle.workers.max=4" "org.gradle.jvmargs=-Xmx3g -XX:MaxMetaspaceSize=768m"; do
  grep -q "^${kv%%=*}=" "$HOME/.gradle/gradle.properties" 2>/dev/null || echo "$kv" >> "$HOME/.gradle/gradle.properties"
done
# Two Android builds at once (36 clang++ through ninja, whatever Gradle's worker cap) took the load
# past 170 with swap full (11/30): every Gradle build takes a machine-wide lock first.
mkdir -p "$HOME/.gradle/init.d"
cp "$(dirname "$0")/one-android-build.gradle" "$HOME/.gradle/init.d/"
# Gradle's worker cap does not reach native code: ninja starts cores + 2 compilers per build. The
# SDK's ninja (one per CMake version Gradle installed) is wrapped to run at most 6 (rerun after a
# new CMake version appears).
for n in "$ANDROID_HOME"/cmake/*/bin/ninja; do
  [ -f "$n" ] || continue
  if file "$n" | grep -q ELF; then mv "$n" "$n.real"; fi
  printf '#!/bin/sh\nexec "$0.real" -j "${NINJA_JOBS:-6}" "$@"\n' >"$n" && chmod +x "$n"
done
