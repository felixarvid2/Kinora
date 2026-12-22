# Making a release

A release is a file: when `docs/releases/vX.Y.Z.md` reaches the default branch,
[`release.yml`](../.github/workflows/release.yml) publishes `vX.Y.Z` with that file as its text.
Changing the file later updates the release.

The workflow builds nothing. It publishes the packages of one CI run, the ones that were installed and
used there, and refuses if

- any job of that run was not green (macOS is the exception: there is no package for it),
- anything but documents has changed since that run's commit,
- a file is not, byte for byte, the one that was prepared.

## Steps

1. Set the version in `Cargo.toml`, `package.json` and `src-tauri/tauri.conf.json`, and push.
2. Wait until the `ci` run of that commit is green.
3. Where the signing key of the Android app is:

   ```sh
   export ANDROID_HOME=…  KINORA_KEY_PASSWORD_FILE=…
   scripts/release-files.py prepare vX.Y.Z <number of the CI run> kinora-release.jks
   ```

   It signs that run's packages and writes `docs/releases/vX.Y.Z/`: the run, the checksums and the
   signatures.
4. Write `docs/releases/vX.Y.Z.md`: what is new, which file is for which device, what has been tested and
   what has not. Commit it with the folder, **without** `[skip ci]`, and push.
5. Look at the `release` run, then at the release and its files.

## The signing key

Android only updates an app with a package signed with the same key. The key is not in this repository and
not among GitHub's secrets: only signatures leave the machine it is on, and those are public in every
package anyway. Whoever loses the key can never update the installed apps again.
