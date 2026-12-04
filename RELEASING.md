# Publishing an update

Installed apps check
`https://github.com/Molinays/MoliCompressor/releases/latest/download/latest.json` at startup and from
**Info → Updates**. Packages are verified with minisign before they run, so a release without a valid
signature is rejected.

## One-time setup

1. The repository **must stay public**: the updater has no token, and `releases/latest/download/…`
   only works on public repositories.
2. Repository → Settings → Secrets and variables → Actions → **New repository secret**:
   - `TAURI_SIGNING_PRIVATE_KEY` — the content of `.tauri/molicompressor.key` (local file, never
     commit it; it is gitignored).
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` — not needed, the key has no password.
3. Back up `.tauri/molicompressor.key`. If it is lost, already installed apps will refuse every
   future update, because the public half is built into them.

The public key lives in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). Replacing the key
means every installed copy has to be updated by hand once.

## Releasing

1. Bump the version in three places (they must match, `tauri-action` uses the config value for the
   tag and the updater compares it with the installed one):
   - `src-tauri/tauri.conf.json` → `version`
   - `src-tauri/Cargo.toml` → `version`
   - `package.json` → `version`
2. Commit, then tag and push:

   ```bash
   git tag v1.0.4
   git push origin v1.0.4
   ```

3. The `Release` workflow:
   - builds the signed **Windows** installer (`MoliCompressor_<ver>_x64-setup.exe`) and the
     **Linux** AppImage (`MoliCompressor_<ver>_amd64.AppImage`);
   - adds a single-file Windows portable executable
     (`MoliCompressor_<ver>_portable.exe`) with the app, FFmpeg and FFprobe to the GitHub release;
   - uploads the packages to the GitHub release (created on the tag);
   - the `manifest` job downloads the `.sig` files and writes a single `latest.json` with the
     `windows-x86_64` and (when the AppImage built) `linux-x86_64` entries, then uploads it.
     A failed Linux bundle does not block the manifest: Windows users must still be able to update.

   The release is live when the job finishes, so the next startup of every installed app offers the
   update.

The app sets `requireSignedVersion`, so the version in the manifest must be the one recorded in the
signature's trusted comment (`version:1.0.4`). Builds made with `@tauri-apps/cli` 2.12 or newer (the
project pins `^2`) record it automatically; do not replace `latest.json` with a hand-written one.

## Verifying a release

- `latest.json` must exist in the **latest** release (the endpoint is `releases/latest/download/…`),
  not only in an older tag: a release published without it makes every update check fail.
- Every platform listed must have a `signature` and a `url` that resolves (open it in a browser: it
  downloads the installer).
- Install the previous version, let it update, and check that the version in **Info → System**
  changed.
- A manual check is available in **Info → Updates → Check now**; the outcome is also written to the
  Console (`↑ update check: …`).

## Notes

- `resources/ffmpeg.exe` / `ffprobe.exe` are not in the repo; the workflow downloads them (gyan.dev
  on Windows, johnvansickle static build on Linux) before bundling.
- The portable Windows exe updates through the NSIS installer, so an updated portable copy ends up
  installed under `%LOCALAPPDATA%` instead of staying portable.
- The Linux AppImage is replaced in place; a distro package (deb/rpm) would not be updated by the
  app.
- Local signed build:

  ```bash
  export TAURI_SIGNING_PRIVATE_KEY="$PWD/.tauri/molicompressor.key"
  export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""
  npx @tauri-apps/cli build --bundles nsis
  ```
