# Releasing

What the repository's workflows build, and where every artifact ends up.

## Pre-releases and stable releases

A push to `main` runs `.github/workflows/ci.yml`, which calls `emuforge/forge`'s shared
`emulator.yml` and `emulator-release.yml` workflows. When every job passes, it publishes a GitHub
pre-release named by the commit's short hash (prefix `gbemu-<commit>`). Pushing a version tag
(such as `0.1.0` or `v0.1.0`) publishes a stable release with clean filenames (prefix `gbemu`);
tags containing a hyphen suffix (such as `0.1.0-rc.1`) publish as a tagged pre-release with prefix
`gbemu-<tag>`.

Release notes for stable version tags are maintained in [Releases](releases.md) and extracted from
the matching `## <VERSION>` section when cutting a tag with `./harness release`. Pre-release notes
use the commit message, followed by the CI report.

Artifacts published for each release (shown with `<prefix>` = `gbemu-<commit>` on `main` or
`gbemu` on a stable tag):

| File | What |
|---|---|
| `<prefix>-x86_64-linux-glibc.AppImage`, `.tar.gz` | standalone Linux x86-64 app (glibc 2.28+, includes `libgbemu_libretro.so`) |
| `<prefix>-x86_64-linux-lab.tar.gz` | compatibility lab (`gbemu-lab`) for Linux x86-64 glibc |
| `<prefix>-x86_64-linux-libretro.zip` | dual-export libretro + `forge-c` core (`gbemu_libretro.so`), `.info`, and `install-retroarch.sh` (Linux x86-64 glibc) |
| `<prefix>-aarch64-linux-glibc.AppImage`, `.tar.gz` | standalone Linux arm64 app (glibc 2.28+, includes `libgbemu_libretro.so`) |
| `<prefix>-aarch64-linux-lab.tar.gz` | compatibility lab (`gbemu-lab`) for Linux arm64 glibc |
| `<prefix>-aarch64-linux-libretro.zip` | dual-export libretro + `forge-c` core (`gbemu_libretro.so`), `.info`, and `install-retroarch.sh` (Linux arm64 glibc) |
| `<prefix>-x86_64-linux-musl.AppImage`, `.tar.gz` | standalone Linux x86-64 app (musl / Alpine) |
| `<prefix>-x86_64-linux-musl-lab.tar.gz` | compatibility lab (`gbemu-lab`) for Linux x86-64 musl |
| `<prefix>-x86_64-linux-musl-libretro.zip` | dual-export libretro + `forge-c` core (`gbemu_libretro.so`), `.info`, and `install-retroarch.sh` (Linux x86-64 musl) |
| `<prefix>-aarch64-linux-musl.AppImage`, `.tar.gz` | standalone Linux arm64 app (musl / Alpine) |
| `<prefix>-aarch64-linux-musl-lab.tar.gz` | compatibility lab (`gbemu-lab`) for Linux arm64 musl |
| `<prefix>-aarch64-linux-musl-libretro.zip` | dual-export libretro + `forge-c` core (`gbemu_libretro.so`), `.info`, and `install-retroarch.sh` (Linux arm64 musl) |
| `<prefix>-universal-macos.zip` | universal macOS app (`gbemu.app`, arm64 + x86-64) |
| `<prefix>-universal-macos-libretro.zip` | universal dual-export libretro + `forge-c` core (`gbemu_libretro.dylib`), `.info`, and `install-retroarch.command` |
| `<prefix>-arm64-ios.ipa` | unsigned/ad-hoc iOS arm64 app for sideloading |
| `<prefix>-arm64-ios-core.zip` | iOS arm64 `forge-c` / libretro core framework |
| `<prefix>-x86_64-windows.zip` | portable Windows x86-64 folder (`gbemu.exe` with static MSVC CRT and `gbemu_libretro.dll`) |
| `<prefix>-x86_64-windows-libretro.zip` | dual-export libretro + `forge-c` core (`gbemu_libretro.dll`), `.info`, and `install-retroarch.bat` |
| `<prefix>-arm64-android.apk` | signed Android arm64 app |
| `<prefix>-arm64-android-libretro.zip` | dual-export libretro + `forge-c` core (`gbemu_libretro_android.so`) and `.info` |
| `<prefix>-wasm32.zip` | zero-import WebAssembly core (`gbemu.wasm`, `gbemu.json`, `emuforge-wasm.mjs`, `emuforge-wasm.d.ts`, `COPYING`, `ATTRIBUTION.md`) |
| `SHA256SUMS` | SHA-256 checksums of all release artifacts above |
| `ci-report.json` | CI job summary, outcomes, and timings (added after publishing, so not in `SHA256SUMS` and not attested) |

Every release file carries a GitHub build provenance attestation:

```sh
gh attestation verify <file> --repo emuforge/gbemu --signer-repo emuforge/forge
```

`gbemu --version` prints the release version or commit hash that a binary was built from.

## Local release builds

All release packages are built by `emuforge/forge`'s scripts in `../forge/release/` (requiring a
sibling `forge` checkout):

- **Linux (glibc and musl, via Docker or Podman):**

```sh
../forge/release/build-linux.sh .
../forge/release/check-linux.sh gbemu target/release-linux/dist "$(git rev-parse --short=7 HEAD)-local"

LIBC=musl ../forge/release/build-linux.sh .
LIBC=musl ../forge/release/check-linux.sh gbemu target/release-linux-musl/dist "$(git rev-parse --short=7 HEAD)-local"
```

  `glibc` builds run inside `forge`'s `manylinux_2_28` container targeting glibc 2.28+; `musl`
  builds run inside Alpine 3.21 with dynamic musl linking (`-C target-feature=-crt-static`) so
  `dlopen` and `libgbemu_libretro.so` work on musl distributions.

- **macOS (on a Mac):**

```sh
../forge/release/build-macos.sh .
```

  Builds a universal (`arm64` + `x86_64`) `gbemu.app` bundle and `-universal-macos-libretro.zip`.

- **iOS (on a Mac with Xcode):**

```sh
../forge/release/build-ios.sh .
```

- **Windows (on Windows with MSVC):**

```sh
../forge/release/build-windows.sh .
```

  Links the static MSVC CRT (`+crt-static`), verifies in-box system DLL imports, and checks
  `retro_*` and `emuforge_*` exports on `gbemu_libretro.dll`.

- **Android (with Android NDK and `cargo-ndk`):**

```sh
../forge/release/build-android.sh .
```

- **WebAssembly (with `wasm32-unknown-unknown` target and optional `wasm-opt`):**

```sh
../forge/release/build-wasm.sh .
```

  Builds `apps/gbemu-wasm` with `+simd128` and fat LTO, optimizes with `wasm-opt -O3` when
  available, and smoke-tests zero host imports under Node.js.

## Workflows

| Workflow | Runs on | Does |
|---|---|---|
| `ci.yml` | pull requests, pushes to `main`, version tags (`[0-9].*`, `v[0-9].*`) | runs `emuforge/forge`'s `emulator.yml` (`format`, `clippy`, `tests`, `bins`, `licenses`, `markdown`) and `emulator-release.yml` (Linux x86-64/arm64 glibc + musl, universal macOS, iOS arm64, Windows x86-64, Android arm64, WebAssembly wasm32, and GitHub release publishing) |
| `report.yml` | completion of each `ci.yml` run | runs `emuforge/forge`'s `build-report.yml`: uploads `ci-report.json` to the release, posts a Discord build notification, and dispatches refreshes of `hub`, `wasmemu`, and `emuforge.org` |

CI has no game files and no original boot ROMs: tests requiring external test suites (`CHIP_TESTS`)
report "Not run" and pass there. The `firmware` feature of `gbemu-dev` is never enabled in CI or in
any published build.
