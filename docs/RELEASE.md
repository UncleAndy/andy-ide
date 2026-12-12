# Publishing a release

One tag, one release. Pushing a tag that matches the version in `Cargo.toml` builds every
platform on GitHub runners and gathers the results into one release page; nothing is
uploaded by hand.

## Before the tag

1. **The version.** `version` stands in `[workspace.package]` of `Cargo.toml`, and every crate takes
   it from there (`version.workspace = true`). The workflow reads that line and refuses to build when
   the tag disagrees with it: a release named 0.1.0 whose window says 0.0.9 cannot be made sense of
   later.
2. **The notes.** `docs/release-notes/<version>.md` becomes the body of the release page. Without
   the file the page is a single heading with the version in it, which is a page nobody reads.
3. **The changelog.** `CHANGELOG.md` gets a section for the version, with the date.
4. **The gates, on this machine.** They also run in the workflow, on a machine that is not this one:

   ```sh
   nix develop --command bash -lc '
     export CARGO_TARGET_DIR=$HOME/.cache/andy-ide-target
     cargo fmt --check
     cargo clippy --workspace --all-targets -- -D warnings
     cargo test --workspace --no-fail-fast -- --skip real_
     cargo test -p andy-ide --bin andy-ide real_ -- --test-threads=1'
   ```

The toolchain is the one in `rust-toolchain.toml` (1.95.0), installed by `rustup` on the runner — the
same toolchain the gates above use, but not necessarily the same patched point release as a local nix
toolchain. A lint the runner's `clippy` knows and this one does not is a red build: the fix belongs in
the code, not in the workflow, and `RUSTFLAGS` or `-A` in the workflow is how a release quietly starts
shipping code the maintainer never saw.

The `test` job also needs a language server: one check starts a real `rust-analyzer` and asks it for a
definition. The job installs the component (`rustup component add rust-analyzer`) and asks it its
version before anything else runs — a `rust-analyzer` on `PATH` is not a working server, and a rustup
proxy whose toolchain has no component starts happily and leaves without a word. That check runs alone
and with `--nocapture`, so a failure is a sentence about the server rather than a line number.

## The tag

```sh
git tag -a v0.1.0 -m "andy-ide 0.1.0"
git push origin main
git push origin v0.1.0
```

The last push is the release: `.github/workflows/release.yml` runs on `v*`.

## What the workflow builds

| Job | Runner | Result |
|:--|:--|:--|
| `version` | ubuntu-24.04 | the version, and the check that the tag is that version |
| `test` | ubuntu-22.04 | `fmt`, `clippy -D warnings`, and the deterministic tests |
| `linux` | ubuntu-22.04, ubuntu-24.04-arm | `andy-ide-<version>-{x86_64,aarch64}-unknown-linux-gnu.tar.gz` |
| `appimage` | ubuntu-22.04 | `andy-ide-<version>-x86_64.AppImage`, unpacked once to prove it holds the program |
| `windows` | windows-latest | `andy-ide-<version>-x86_64-pc-windows-msvc.zip` |
| `macos` | macos-14 | both architectures `lipo`-ed into one, `andy-ide-<version>-universal.app.zip` |
| `publish` | ubuntu-24.04 | one `SHA256SUMS`, the notes, one release page |

Ubuntu 22.04 is not an accident: glibc 2.35 is the oldest the release is expected to run on, and a
binary built against it also runs on everything newer. A build on `ubuntu-latest` would ask the newest
glibc of everybody who downloads it.

The arm runners (`ubuntu-24.04-arm`) are free for public repositories. On a private one that job fails
and the rest of the release still lands.

## When a runner disappears

A retired runner label does not fail like code does: the job never starts, it is reported as cancelled, and
`publish` — which waits on every platform through `needs` — is skipped with it. That is what a release named
0.3.0 hit: `macos-14` is no longer offered, the macOS job was cancelled in one second, and four finished
platforms were thrown away.

The workflow now treats macOS as optional (`continue-on-error: true`) and `publish` runs when the version and
the three essential platforms are green. If the macOS archive is missing, the release body says so on its own
line, because a page that silently lacks a platform is worse than one that admits it. Runner labels follow
GitHub's current list — `macos-26` is the Apple-silicon label as of this writing, `macos-26-intel` the Intel
one — and a label that has been retired fails exactly this way.

## Draft or published

A tag push publishes at once. `Actions` → `release` → `Run workflow` builds the same thing from `main`
without a tag and leaves it as a **draft** (`draft: true` by default), which is the way to look at the
artifacts before anybody else does; a draft is a real release that nobody can see until `Publish` is
pressed.

Re-running a failed `publish` job adds to the release that already exists (`gh release upload
--clobber`) instead of failing on its existence, and the workflow never moves a tag.

## Signing macOS

Two secrets, both optional:

- `MACOS_SIGN_IDENTITY` — a Developer ID Application certificate, already in the runner's keychain.
  Without it the bundle is signed ad-hoc (`codesign --sign -`) and runs after `xattr -d
  com.apple.quarantine`.
- `MACOS_NOTARY_PROFILE` — a `notarytool` keychain profile. When it is set, the zip is submitted, waited
  on, and the bundle stapled.

Neither is needed for the release to exist. Without them the release notes tell the person what to do on
the first launch, and say why.

## What is not in the pipeline

- No Windows code signing: an `.exe` signed with a commercial certificate is a subscription, and
  SmartScreen says so once instead.
- No `.deb`, `.rpm` or flatpak. The AppImage and the tarball are the two ways in; a package needs a
  maintainer for each distribution, which is a different job from publishing a build.
- No update channel. The AppImage can carry a `zsync` file later; nothing reads one today.
- The AppImage and the macOS bundle can only be built on a runner or a desktop of that system. This
  machine cannot check them: its compiler is Nix's, so the interpreter of the binary points into
  `/nix/store` and `linuxdeploy`'s `ldd` gives up, and the sandbox has no `/bin/sh`, which the AppImage
  tools need to start. What is checked here is everything before that: the tools are downloaded and
  unpacked, the AppDir is assembled, and the workflow itself unpacks the finished AppImage and looks for
  the window inside it.
