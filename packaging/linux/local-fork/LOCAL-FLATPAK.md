# Local PhotoCraft Flatpak fork

This procedure keeps `app/ai.storyteller.photocraft/<arch>/stable` and the existing user
Flatpak profile. It reuses the finished release's desktop file, MIME registration, icons,
permissions, SDK/Platform and CUPS tools; it swaps matching fork GUI and CLI executables and
refreshes source notices and the AppStream release marker. Flatpak regenerates desktop exports.
The candidate alone has `PHOTOCRAFT_DISABLE_UPSTREAM_UPDATES=1`; PhotoCraft's updater does not
replace it. Rebuild and redeploy the local bundle to update it. No persistent XWayland override
and no preference change is required. Do not use the upstream `flatpak-bundle.sh` smoke test
without `--no-test`: its default is a real `flatpak install --reinstall`.

## Prepare (while the normal app is still open)

Run with Bash on the machine that will run Flatpak. Requires Flatpak, Git, Python 3, GNU coreutils,
and Rustup. No extra packaging dependency or system-level install is required. Choose a durable
private work directory outside the source checkout; do not keep your only backup in `/tmp`.

```sh
repo=$(pwd -P)  # PhotoCraft fork repository, on a committed source revision
local_fp="$repo/packaging/linux/local-fork/photocraft-flatpak-local"
umask 077
root=${XDG_DATA_HOME:-$HOME/.local/share}/photocraft-local-fork
mkdir -p "$root"
work=$(mktemp -d "$root/work.XXXXXXXX")

# Only if the official user remote and SDK are not already set up:
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user flathub org.freedesktop.Sdk//26.08
# rustup install <exact channel listed in rust-toolchain.toml>, if not already installed

"$local_fp" snapshot "$work"
"$local_fp" inputs "$work" "$repo"
"$local_fp" cargo "$work" "$repo" build --release --locked \
  -p photocraft -p photocraft-cli --features heif --bins
"$local_fp" bundle "$work" "$repo" "$work/cargo-target/release"
```

The compiler is the pinned host Rust release, but the C toolchain, glibc and libraries are from
the 26.08 SDK. Do not substitute a host or Nix-linked binary. Build from a clean commit, and use
the same exact commit for `bundle`; don't switch or edit the checkout while Cargo runs. The helper
records the base OSTree revision, source commit, SDK commit, dependency pins and binary SHA-256s
inside `/app/share/doc/photocraft/local-build.txt`. Keep the SDK/Platform commit if strict rebuild
comparability matters: the Flathub 26.08 branch can receive runtime updates. The helper does not
promise byte-identical release binaries across toolchain/runtime changes.

`snapshot` does a read-only export of the live app's deployed commit, then verifies the resulting
bundle by installing into a private QA Flatpak user installation (separate HOME/XDG data). It does
not touch the normal installation. Keep `rollback.flatpak`, `rollback.flatpak.sha256`,
`rollback.commit`, and the related ref/origin/permissions files even after candidate build. Back them
up separately. For another rebuild, reuse the verified *upstream* snapshot rather than snapshotting
your fork as the rollback. Use a new candidate output location, or move the old `fork.flatpak` and
its checksum out of `WORK` so it cannot be overwritten. Before packaging, the QA installation must
be on `rollback.commit`; see the scratch reinstall command below.

## Validate the candidate in QA

```sh
id=ai.storyteller.photocraft
(cd "$work" && sha256sum -c rollback.flatpak.sha256 fork.flatpak.sha256)
"$local_fp" qa "$work" install --bundle --reinstall --no-deps --no-related "$work/fork.flatpak"
"$local_fp" qa "$work" info --show-commit "$id"
"$local_fp" qa "$work" info --show-permissions "$id" > "$work/fork.permissions"
diff -u "$work/rollback.permissions" "$work/fork.permissions"  # only the updater key

# These should report the expected version and short source SHA, and the GUI launch should
# not start or change your live profile. Use a private compositor to exercise Wayland behavior.
"$local_fp" qa "$work" run --no-documents-portal "$id" --version
"$local_fp" qa "$work" run --no-documents-portal --command=photocraft-cli "$id" --version
"$local_fp" qa "$work" run --no-documents-portal --command=sh "$id" -ec '
  test "$PHOTOCRAFT_DISABLE_UPSTREAM_UPDATES" = 1
  test "$XDG_DATA_HOME" = "$HOME/.var/app/ai.storyteller.photocraft/data"
  cat /app/share/doc/photocraft/local-build.txt
  ldd /app/bin/photocraft
  ldd /app/bin/photocraft-cli
  sha256sum /app/bin/photocraft /app/bin/photocraft-cli
'
```

`--show-permissions` should differ only by the new `PHOTOCRAFT_DISABLE_UPSTREAM_UPDATES=1`
environment key (and `[Environment]` header if new). No `ldd` line may contain `not found` or a
host store/build path. Compare hashes to provenance. QA also allows testing the full candidate
(e.g. clipboard with a private Wayland compositor) while the normal PhotoCraft stays open. Don't
point QA at live application data or sign into a normal remote. For XWayland compatibility use the
existing per-launch options `--nosocket=wayland --socket=x11` when requested; do not configure a
permanent override. Scratch rollback is the same supported reinstall against QA:

```sh
"$local_fp" qa "$work" install --bundle --reinstall --no-deps --no-related "$work/rollback.flatpak"
test "$("$local_fp" qa "$work" info --show-commit "$id")" = "$(cat "$work/rollback.commit")"
```

## Real cutover (separate explicit operator decision)

No helper above changes the real app ref, stops the normal app or alters real overrides. The
following is deliberately manual. Save any in-flight work. The old instance can continue after the
ref switches; it does not adopt the new binary. Let the user finish and close it normally before
starting the new one. Do not `flatpak kill`, force-quit, or run old and new binaries concurrently
against the same profile. A consistent user-data backup, if desired, must be captured *after* old
PhotoCraft has stopped writing and *before* launching the fork, not while the old app is writing.

```sh
id=ai.storyteller.photocraft
# Check this is still the expected original deployment and archive before changing it.
(cd "$work" && sha256sum -c rollback.flatpak.sha256 fork.flatpak.sha256)
test "$(flatpak info --user --show-commit "$id")" = "$(cat "$work/rollback.commit")"
flatpak info --user --show-permissions "$id"
# Only after the operator authorizes switching the live ref:
flatpak install --user --bundle --reinstall --no-deps --no-related "$work/fork.flatpak"
flatpak info --user "$id"
flatpak info --user --show-permissions "$id" | diff -u "$work/rollback.permissions" -
# Expected difference: the candidate-only updater environment key.
```

After any unsuccessful install, inspect the commit with `flatpak info` before retrying: the
ref may already have switched, even if cleanup failed while an older deployment was retained.
Do not force removal or repeat ref switches while the user is still running old code.

The ref, desktop ID, MIME handlers, user overrides, portal grants and app data stay associated with
the same app ID. Do not use `flatpak uninstall --delete-data` or change overrides. Before the user
starts the fork, and once the old instance is closed normally, copy the entire profile if one
exists (no separate copy is required merely to switch back the exported application commit):

```sh
if [ -d "$HOME/.var/app/$id" ]; then
  backup=$(mktemp -d "$work/profile.XXXXXXXX")
  cp -a --reflink=auto "$HOME/.var/app/$id" "$backup/"
fi
# User restarts with the normal desktop entry, or uses existing one-shot display flags if needed.
```

## Real rollback

Quit the fork normally after saving or exporting work. Verify the archived bundle checksum and
reinstall it; this is an exact commit rollback regardless of whether the upstream origin will
serve the old commit. It does not remove the application profile. The original app continues to
use the same identity and will launch only when the user restarts it.

```sh
(cd "$work" && sha256sum -c rollback.flatpak.sha256)
flatpak install --user --bundle --reinstall --no-deps --no-related "$work/rollback.flatpak"
test "$(flatpak info --user --show-commit "$id")" = "$(cat "$work/rollback.commit")"
test "$(flatpak info --user --show-origin "$id")" = "$(cat "$work/rollback.origin")"
flatpak info --user --show-permissions "$id" | diff -u "$work/rollback.permissions" -
```

Do **not** restore the profile backup by default: it would remove preferences and recovery state
written since cutover. If a config migration actually makes the old app unusable, keep both copies
and with the user's approval move the new profile aside and restore the quiescent copy. Normal
image documents are outside the app profile; export anything important before downgrading, and do
not assume an older app can reopen files written with newer features.
