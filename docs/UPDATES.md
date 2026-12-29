# Releases and updates

## Distribution architecture

The source repository `john102594/CabinetCraft` stays **private**. Installers
and release assets are published to the separate **public** repository
`john102594/CabinetCraft-releases`, which also serves as the update feed. Users
do not need a GitHub token.

## One-time setup (owner)

- Create the public repository `john102594/CabinetCraft-releases` (already
  created).
- Create a fine-grained PAT with `Contents: Read and write` on
  `john102594/CabinetCraft-releases` and add it as the `RELEASES_TOKEN` secret
  in the private source repository:

  ```sh
  gh secret set RELEASES_TOKEN -R john102594/CabinetCraft
  ```

- Optional: set the repository variable `RELEASE_REPO` to override the release
  target (defaults to `john102594/CabinetCraft-releases`).
- Optional: the `HOMEBREW_TAP_TOKEN` secret updates the Homebrew tap when it is
  configured.

## Publishing a version

The Release workflow (`.github/workflows/release.yml`) builds the desktop app for
Linux x86_64, macOS arm64/x86_64 and Windows x86_64, and attaches seven assets to
the public releases repository:

- `cabinetcraft-linux-x86_64.tar.gz`
- `cabinetcraft-macos-arm64.tar.gz`, `cabinetcraft-macos-arm64.dmg`
- `cabinetcraft-macos-x86_64.tar.gz`, `cabinetcraft-macos-x86_64.dmg`
- `cabinetcraft-windows-x86_64.zip`, `cabinetcraft-windows-x86_64.msi`

To publish a version:

1. Bump `[workspace.package] version` in `Cargo.toml` and update
   `Cargo.lock` (for example by running `cargo check --workspace`), then commit
   the change.
2. In the private source repository, do one of:
   - Push a tag `vX.Y.Z` for that commit; or
   - Create and publish a GitHub Release from the UI for that tag.

Both events run the same build and release jobs. The workflow verifies that the
tag (`vX.Y.Z`) matches the workspace version reported by
`cargo pkgid -p cabinetcraft`; bump the version before tagging. It generates the
release notes from the private source repository and creates or updates the
release in `$RELEASE_REPO` with title `CabinetCraft $TAG` and the `--prerelease`
flag while the app is in early alpha. If the release does not exist yet it runs
`gh release create --prerelease`; if it already exists it uploads the freshly
built assets with `gh release upload --clobber`, so re-runs and UI-published
releases are idempotent. The workflow also updates the Homebrew tap when
`HOMEBREW_TAP_TOKEN` is configured; its formula and cask download URLs point to
`john102594/CabinetCraft-releases`.

Publishing a UI release for a brand-new tag can trigger both the tag-push and
release-published builds. Asset uploads stay idempotent (`--clobber`), but the
Homebrew update may run twice. Re-running the workflow (or publishing a UI
release for an existing tag) triggers one run. A manual `workflow_dispatch` run
builds and uploads workflow artifacts only; it skips the version guard and never
creates or updates a GitHub Release.

### Version precondition

The public releases repository starts empty. The current app reports `0.29.0`,
while the old private-repo tags `v0.10.12` and `v0.8.12` were not copied. The
updater only offers releases newer than the version running locally, so the next
published tag must be newer than `v0.29.0` (or the workspace version must be
bumped to match the tag).

## In-app updater

- **Startup check:** enabled by default and configurable in Settings.
- **Help → Check for updates…:** runs the check on demand.
- **Top-bar “Update to …” button:** appears when a newer semver release is
  available. Prereleases are included.
- **Update window:** shows the release notes, the asset digest when GitHub
  provides it, and a **Download and install** button. Downloads rely on
  HTTPS/GitHub transport; the app does not perform a separate hash check.

The updater reads releases anonymously from the public
`john102594/CabinetCraft-releases` repository; no token is needed for normal
installations. Because releases are published as prereleases, it reads the
releases list instead of `/latest`.

`CABINETCRAFT_GITHUB_TOKEN` remains an optional override for testing or
private mirrors of those same hardcoded repository endpoints; it does not point
the updater at a different repository without a source change. When set, it is
sent as a Bearer token for the releases list and asset downloads. For private
mirrors, the app downloads the asset through GitHub's API asset URL with
`Accept: application/octet-stream` and `Authorization: Bearer`, rather than
adding a Bearer header to the browser download URL (which fails with 404). A
public repository works anonymously via `browser_download_url`.

When you accept an update, the app downloads the archive for the current
platform, replaces the installed binaries and restarts automatically when there
are no unsaved documents. If unsaved documents exist, it tells you to save and
restart instead.

### Platform specifics and caveats

- **Linux:** uses `cabinetcraft-linux-x86_64.tar.gz`. Automatic replacement
  works for writable, non-managed install directories (for example
  `~/.local/bin` or a portable extraction): it atomically replaces
  `cabinetcraft` and `cabinetcraft-render`. Homebrew-managed installs
  (Cellar/Caskroom paths) are detected and the updater refuses in-place
  replacement, telling the user to run `brew upgrade`. Other read-only
  directories are not replaced and suggest a manual download from the release
  page.
- **Windows:** uses the zip for portable installs when the folder is writable.
  For MSI/Program Files installs it runs the elevated installer (UAC prompt).
- **macOS:** uses `cabinetcraft-macos-<arch>.tar.gz` to replace a writable
  `CabinetCraft.app` bundle, including an app in a writable location. In-place
  bundle updates replace only the binaries inside
  `CabinetCraft.app/Contents/MacOS` (not `Info.plist` or resources) and rely on
  ad-hoc signing; for full bundle updates use the DMG or Homebrew cask. DMG or
  Homebrew installs that are not auto-replaceable fall back to manual DMG
  installation or `brew upgrade --cask`.
- The macOS builds are **ad-hoc signed** by `scripts/macos-app.sh`, not
  Developer ID signed or notarized.

## Testing and troubleshooting

- If no update is offered, check network access and that the candidate release in
  the public releases repository has a higher semver than the running app. If you
  are testing against a private mirror, check `CABINETCRAFT_GITHUB_TOKEN`.
- If download/installation fails, verify the install directory is writable or
  use the manual release page/installer.
- Headless screenshot mode and tests never auto-check for updates.
