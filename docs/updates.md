[Barlets](../README.md) / Delivery

# Installation and updates

**Installer** — `BarletsSetup-x64.exe` installs under `%LOCALAPPDATA%\Programs\Barlets` for the current Windows user. Startup and the desktop shortcut are optional. Settings live separately in `%LOCALAPPDATA%\Barlets`.

**Portable** — Extract the complete `Barlets-portable-x64.zip` into a writable folder and use the top-level `Barlets.exe`. The launcher, marker, `current.json` and version folders belong together. This layout supports in-place updates and rollback. A standalone executable outside the managed layout cannot update itself.

**Privacy** — [Send usage statistics](privacy.md) is checked on a fresh install. Rerun setup to change it. Updates preserve your choice. Portable copies do not report usage.

## Update controls

Open **General → Updates**. Periodic checks are enabled by default and run every 30 minutes. Manual checks work with scheduling disabled. A check starts a short-lived worker.

- **Manual install** shows the available version and an Update button. Checking alone leaves the running version in place.
- **Install automatically** appears when **Check automatically** is on in an installed or fully extracted portable copy. Turning checks off also clears the installation switch. Turning checks back on leaves installation manual until you opt in again.
- With both switches on, a release found by a scheduled or manual check downloads, verifies, installs and restarts Barlets. Pending edits, a speed test or a command in progress can defer the restart.

### Update notifications

Use **General → Notifications → Barlets update** to turn update alerts on or off. With manual installation, a scheduled check can tell you when a new version is available. With automatic installation, you get a single notification after the new version starts successfully. Select **What’s new** to read its release notes.

The notification uses your chosen screen, corner and duration. If Windows is busy or another alert is visible, Barlets waits up to 30 minutes. An ordinary launch, a skipped update or a rollback never triggers a success notification.

<p align="center">
  <img src="images/update-complete.png" alt="Barlets updated to 0.1.10 with a What’s new button" width="326">
</p>

### Update history

**General → Updates** lists the two most recent versions included in the running build. Select a row to read the highlights in your interface language. Use the version arrows to browse older and newer notes. Esc returns to the list.

A white star marks the running version. Dates refer to publication on GitHub. These notes work offline and describe changes across releases. They cannot start an update. A published version has a direct link to its GitHub release.

<p align="center">
  <img src="images/update-notes.png" alt="Barlets 0.1.10 highlights, a link to the full changelog and a button to read the 0.1.9 notes" width="706">
</p>

### Postponing an update

You can defer installation while an update is downloading. The transfer may finish, but Barlets stays open. A manual offer remains available. Automatic installation waits for a new check.

Barlets also waits for active, paused or queued downloads, download tool installation and unfinished proxy edits. A pinned card, open brightness schedule, brightness adjustment or settings import can postpone the restart. The proxy in **Downloads** leaves the update connection unchanged.

When your copy is ahead of the signed stable release, Barlets shows that status and offers no downgrade. The highest accepted version still applies to future update checks.

## One GitHub release channel

The updater uses [stable releases of this repository](https://github.com/mikitajr/Barlets/releases). It carries no GitHub credentials. A draft can be tested locally. Anonymous clients need the assets of a [public release](https://docs.github.com/en/rest/releases/assets#get-a-release-asset).

The [manifest verifier](../delivery/src/manifest.rs) checks the Ed25519 signature against the embedded public key before accepting the payload. It checks the repository, channel, platform, version, timestamps, installer name and size. The helper verifies the offer again before downloading from the fixed release location. It verifies the installer length and SHA-256 before launch. Barlets scales the transfer time limit with the signed installer size up to 15 minutes. A stalled read has a separate 20-second timeout.

Updates are staged in a separate version directory. The [installer transaction](../delivery/src/transaction.rs) checks whether the new process starts and responds. Failure restores the previous build and blocks the failed version. A fresh check can retry an interrupted transfer. Preferences survive both paths.

## Testing beside a stable install

A branch or commit cannot trigger the stable updater. A newer published release with a valid signed manifest is required. A fresh profile gets the default taskbar layout. Updating an existing profile preserves its selections.

Use a separate target directory for an isolated development build.

```powershell
cargo build --locked --release --features local-preview --target-dir target/preview-build --bin barlets --bin barlets-feed --bin barlets-speed
./target/preview-build/release/barlets.exe
```

This build uses `%LOCALAPPDATA%\Barlets Preview`, a separate window class and its own quota feed. It skips release checks and usage reporting. **General → Updates** identifies the preview, states that updates are disabled and shows release history. Open the installed or portable copy to update it. The preview yields to the stable app and installer when idle. Use the feed built alongside it for development. The normal packaging command builds without this feature.

## Build and verify

Run from the root of a Windows x64 checkout with Rust MSVC and the Windows SDK.

```powershell
pwsh -File ./tools/package.ps1
cargo test --locked --manifest-path delivery/Cargo.toml --features bundle --all-targets
```

Local packages go to `dist/local`. They require no publisher key. The bundle tests use the files staged by the packaging command.

### Release check for maintainers

Set matching versions in the application and delivery manifests and lockfiles. Add the version to the [release catalog](../src/updates/notes.rs), provide the [localized highlights](../src/view/settings/releases.rs) and record the publication date in UTC when preparing the stable tag. Leave the date empty for a preview. On the publisher machine, use the existing signing identity. Replacing it breaks trust for installed clients.

```powershell
pwsh -File ./tools/package.ps1 -SignManifest
./delivery/target/release/barlets-publish.exe verify
pwsh -File ./tools/rehearse-update.ps1
```

The rehearsal needs an interactive desktop with Barlets closed. It builds an isolated predecessor that reads the local release files in place of HTTP. It exercises manual and scheduled checks, opt-in, restart and rollback. Only the test predecessor uses this transport.

Attach these four files from `dist` to a draft tagged with the matching version.

- `BarletsSetup-x64.exe`
- `Barlets-portable-x64.zip`
- `barlets-stable.json`
- `SHA256SUMS.txt`

Verify the uploaded bytes before publication. The signed manifest authenticates the installer for the updater. It is separate from Windows Authenticode. The manifest expires after 180 days. The publisher tool and its private key stay off the distribution path.
