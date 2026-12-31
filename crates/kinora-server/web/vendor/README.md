# HLS playback in Kinora Server

The server ships the unmodified light distribution of
[HLS.js v1.7.5](https://github.com/video-dev/hls.js/releases/tag/v1.7.5)
under Apache-2.0. The viewer loads this file from the same origin only
when using server conversion. On browsers without Media Source Extensions
the player falls back to native HLS when available. The file
`hls.LICENSE.txt` contains the upstream notices and the Apache license.
Kinora handles subtitles via HTML video tracks or server burn-in.

The npm tarball integrity recorded for `hls.js@1.7.5` is
`sha512-QeE7+eC4fQ5LoeUbfg86tf6M5Nr9LMPMtRCRN42SsKM7AAKGjNULFFlWfKlNZDtBbFBmwQ8VM/pKIcx7TvNE5g==`.
To reproduce the checked-in browser asset, in a temporary directory run

```sh
npm pack hls.js@1.7.5 --ignore-scripts
tar -xOf hls.js-1.7.5.tgz package/dist/hls.light.min.js >hls.light.min.js
echo 'f7e2119b620b9e46b765e9fb85c4ef8a6295b07cf29b87907425103d76518a7f  hls.light.min.js' | sha256sum --check
```

On upgrades, review upstream notices, pin a new version and integrity value,
then run `scripts/test-server-web.py` against a fresh server build.
