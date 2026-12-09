# monti-git

Friendly git dashboard and graph for Mac and Windows (Tauri + SvelteKit + TypeScript).

## Install

Download the installer from the [latest release](https://github.com/joacomonte/monti-git/releases/latest):
- Mac: the `universal.dmg` (Apple Silicon and Intel). The first time, right click → Open (the app isn't notarized).
- Windows: the `-setup.exe`. If SmartScreen warns, "More info" → "Run anyway".

After that it updates itself: at launch it installs any new version and restarts.

## Dev

```bash
pnpm install
cargo install cargo-sweep --locked --root .tools # once: trims src-tauri/target/ after each `pnpm tauri …`
pnpm tauri dev
```

## Release

1. Bump `version` in `src-tauri/Cargo.toml` (e.g. `0.2.0`).
   Add its entry at the top of `src/lib/changelog.json`: the app shows it after updating, and it becomes the release text.
2. Commit, then `git tag v0.2.0 && git push origin main v0.2.0`.
3. On this Mac, with the tagged commit checked out: `sh scripts/release-mac.sh`. It builds for Apple Silicon (no need
   to wait for CI) and uploads the `.dmg` and the updater files to the draft release.
4. The `release` workflow creates the draft, builds Windows, waits (up to 40 min) for the Mac files, then writes
   `latest.json` and publishes. If the Mac files never arrive the job fails: run step 3 and re-run the job.

Mac builds are Apple Silicon only: Intel Macs don't get new versions (they keep the one installed).

The updater signing key lives outside the repo (`/Users/monti/.config/monti-access/monti-git-updater.key`) and in the
repo secret `TAURI_SIGNING_PRIVATE_KEY`. If it's lost, installed apps can't update anymore: they need a manual reinstall.
