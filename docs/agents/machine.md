# The development machine

The lead agent works on a Linux container (16 cores, 60 GB RAM) with `/dev/kvm` and an NVIDIA GPU passed in,
no Docker daemon. State outside the repository lives under `$TOKULY_DEV_HOME` (default `~/tokuly-dev`) on
a persistent volume; anything installed with `apt` is lost when the container is recreated.

## After the container is recreated

```sh
tools/agent/machine/provision.sh                 # system packages (Postgres, Valkey, clang, mold, QEMU, …), the pinned Rust
# first time on a new machine also: setup-build.sh, setup-android.sh, vm/create-vm.sh
TOKULY_DEV_MEDIAMTX=1 tools/dev/infra.sh up      # native services; NATS may take a while on a big store
nohup tools/agent/machine/memguard.sh  > $TOKULY_DEV_HOME/logs/memguard.log  2>&1 &
nohup tools/agent/machine/diskguard.sh > $TOKULY_DEV_HOME/logs/diskguard.log 2>&1 &
tools/agent/machine/dev.sh api && tools/agent/machine/dev.sh web    # dev API :58081, web :53000
tools/agent/machine/env-check.sh                 # every line must be ok
```

`dev.sh api fresh` recreates the dev database (needed after a migration was edited in place).
Map tiles for the web: `pmtiles serve $TOKULY_DEV_HOME/data/tiles --port 58090 --cors='*'`.

## What keeps parallel agents from breaking the machine

| Limit | Guard |
|---|---|
| Memory: one `rustc` on the generated API crate, a test binary or a binary takes 9–13 GB | `rustc-gate` (installed as `~/.cargo/bin/sccache`, set as `rustc-wrapper`): such a big compilation waits until there is memory for its peak (`rustc-gate: … waits for memory`); one compilation of the API crate and 14 others at a time machine-wide; `memguard.sh`, the last line of defence, kills the largest `rustc` under 8 GB free |
| Rebuilding the same crates per agent | sccache behind the gate, 30 GiB cache, needs `CARGO_INCREMENTAL=0`; the gate takes the worktree and target directory out of the cache key and the outputs (`sccache-rust-basedirs.patch`), so a crate compiled in one worktree is a hit in every other |
| Disk: an agent's build directory grows to 10–100 GB (`cargo test` over many crates links every test binary, ~250 MB each, before running any) | one `CARGO_TARGET_DIR` per agent under `$TOKULY_DEV_HOME/target/`, deleted when its PR merges; test a few crates at a time with `CARGO_PROFILE_DEV_DEBUG=0` and `cargo clean -p` after; `diskguard.sh`; the watchdog names any directory over 20 GB |
| Test leftovers (NATS streams, databases) | testkit removes them at exit and sweeps older runs (#196) |

## Emulator and VM (need `/dev/kvm`)

- Android: `tools/agent/machine/setup-android.sh` installs a JDK, the SDK, the API 34 x86_64 image, AVD `tokuly` and Maestro under `$TOKULY_DEV_HOME`;
  `tools/agent/android.sh start`; `android.sh small <command…>` runs a command on a 320x640 phone instead. One emulator for every agent: installs, `adb shell pm` and `maestro test` wait for its lock even outside `android.sh use` (adb and maestro are wrapped by `machine/emulator-lock`); memguard never kills it. Same device as CI, en-US by default (Gboard turns typed text into kana under ja-JP); for Japanese screenshots sign in first, then `android.sh locale ja-JP`. Release APK: `expo prebuild` then
  `./gradlew assembleRelease -PreactNativeArchitectures=x86_64`.
- Docker: a Debian VM with Docker Engine: `tools/agent/machine/vm/create-vm.sh` once, then `$TOKULY_DEV_HOME/vm/start-vm.sh` and `ssh-vm.sh '<cmd>'`.
- iOS needs macOS: that is the Mac agent's side (`agent:mac`).
- GPU: an RTX 3080 Ti (12 GB; CUDA works with the torch `tools/news-recommender/uv.lock` pins, #876): ML runs keep their venv, datasets, Hugging Face cache and checkpoints under `$TOKULY_DEV_HOME/ml/`, never in the repo, use only public data or `tokuly news-training-export` output from the dev database, and use CPU RAM too (mind memguard).

## The Android release key

Every released APK is signed with one key, and must stay so: a phone installs an update only over the same
key. Keep it for every later release; a lost key means every user uninstalls and reinstalls.

- On the machine: `$TOKULY_DEV_HOME/secrets/android-release.p12` (PKCS12, alias `tokuly`) and
  `android-release.env` (its password), mode 600. Off the machine: encrypted in the repository,
  [`secrets/README.md`](../../secrets/README.md).
- On GitHub: the secrets `ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD` of the environment
  `release`, which only `v*` tags reach; `release.yml` reads them in tag runs.
- Its certificate's SHA-256, for checking an APK (`apksigner verify --print-certs`):
  `CE:C2:66:B1:FD:5F:32:ED:7F:8D:2B:B1:8B:59:F2:52:2F:CC:D8:CF:39:F2:01:8B:FF:1D:4C:89:65:BC:40:B0`.
  `release.yml` pins it (`RELEASE_CERT_SHA256`): a release APK signed by any other key fails. Dry runs sign
  with a key made for the run, never this one.
