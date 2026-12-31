# Making a release

A release is a file: when `docs/releases/vX.Y.Z.md` reaches the default branch,
[`release.yml`](../.github/workflows/release.yml) publishes `vX.Y.Z` with that file as its text.
Changing the file later updates only the notes.

From v1.0.0 onward, new releases are stable by default. To publish a test build, put
`<!-- prerelease -->` on a line of its own in the notes before the first publication.
For a major or minor release candidate, use a unique tag such as
`v3.0.0-rc.1` and matching notes in `docs/releases/v3.0.0-rc.1.md`. The
workflow forces RC tags to be prereleases and leaves the latest stable
release in place. Android and Linux clients on the stable channel skip
prereleases. Install candidates manually.

Use RC numbers 1 through 99 with a zero patch number. The Android build
reserves the 99 version codes immediately below the stable version. For
example, 2.9.1, 3.0.0-rc.1 and 3.0.0 use 2009001, 2999901 and 3000000.
Both Debian packages use `3.0.0~rc.1` internally, so apt will upgrade to
3.0.0. The GitHub filenames retain the SemVer spelling with a hyphen.
Check the [4.0 measurements and acceptance tests](V4_VALIDATION.sv.md) before promoting
a candidate. Build and sign the stable version separately.

The workflow builds nothing. It publishes the packages of the newest CI run of the same code, the ones
that were installed and used there, and refuses if

- any job of that run was not green (macOS is the exception: there is no package for it),
- anything but documents has changed since that run's commit,
- a file is not, byte for byte, the one that was signed.

## Steps

1. Set the version in `Cargo.toml`, `package.json` and `src-tauri/tauri.conf.json`. Update both lockfiles and push.
2. Wait until the `ci` run of that commit is green.
3. Write `docs/releases/vX.Y.Z.md`: what is new, which file is for which device, what has been tested and
   what has not. Commit it **without** `[skip ci]`, and push.
4. The `release` run waits before its job `sign`. The owner of the key opens it, looks at what changed in
   `release.yml` and `scripts/release-files.py` since the last release, and presses
   **Review deployments → release → Approve and deploy**.
5. Look at the release and its files.

To try the key and the files without publishing: **Actions → release → Run workflow**, with the tag of the
version the code has now, and **Only try the key and the files** ticked.

## Standalone Linux server

Use a distinct tag such as `server-v2.9.0` for a server-only release. Select the
exact tested commit and its green `linux-server` job. Download the
`kinora-server-linux-amd64-deb` artifact, verify its digest and extract the
package. Check the version and architecture with `dpkg-deb -f` and generate a
SHA-256 sidecar in the download directory. Upload both files to a draft
with the matching notes in `docs/releases/server-vX.Y.Z.md`. Verify the
uploaded digests, then publish with `--latest=false` to keep the current
desktop and Android release on the app update channel. No Android key is
used for this package.

## The signing key

Android only updates an app with a package signed with the same key. Whoever loses the key can never update
the installed apps again, and GitHub does not show a secret to anyone, so the owner keeps a copy elsewhere.

The key is not in this repository. It is in the environment `release` (**Settings → Environments**), which
must have

- **Required reviewers**: the owner of the key. Without it the workflow refuses to sign.
- **Deployment branches and tags → Selected branches**: only the default branch.
- the secrets `ANDROID_KEYSTORE_BASE64` (`base64 -w0 kinora-release.jks`) and `ANDROID_KEYSTORE_PASSWORD`.

They are secrets of the environment, not of the repository: a secret of the repository can be used by any
workflow on any branch, with nobody asked. The job that has the key cannot write to the repository, and the
one that publishes does not have the key: it gets the signatures, which are public in every package anyway.

### By hand

Where the key is a file, without the environment:

```sh
export ANDROID_HOME=…  KINORA_KEY_PASSWORD_FILE=…
scripts/release-files.py prepare vX.Y.Z <number of the CI run> kinora-release.jks
```

It writes `docs/releases/vX.Y.Z/`: the run, the checksums and the signatures. Commit the folder with the
notes. The workflow then uses those and asks for no approval.

## Upgrade and rollback checks

Use emulators, virtual machines and the [simulated Cast receiver](CAST.md#local-startup-and-interruption-tests-for-20)
for release validation. Physical device tests are optional. Identify the
test environment when reporting playback results.

Run `scripts/check-android-upgrade.py preview1.apk preview2.apk stable.apk`
with two or more official packages of the same ABI, oldest first. This
requires Android build tools (`aapt` and `apksigner`). The check validates
each signature against the pinned signer, package ID, ABI and increasing
version codes. Add `--emulator emulator-5554` with the actual serial of a
fresh disposable AVD to also install and start each build via adb. Static
checks alone cannot establish that the upgraded app runs.

Run `cargo test -p kinora-db rollback_populated_v1` for the populated
library restore check. Before release also back up a test installation,
upgrade it, check playback and restore the original backup. Repeat for
Linux packages on the supported distributions.
