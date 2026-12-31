# Kinora website

Run from the repository root with Node 20+ and the GitHub CLI.

```sh
gh api repos/felixarvid2/Kinora/releases > website/releases.json
node website/build.mjs website/releases.json
python3 -m http.server 3000 --directory website/dist
```

Open `http://localhost:3000/` for Swedish or `/en.html` for English.
For an offline build, run `node website/build.mjs` without the JSON file.
Download buttons then point to the GitHub releases list.
Each server architecture uses the first stable release with the matching
server package, including separate `server-vX.Y.Z` releases. Android and
desktop clients use `vX.Y.Z` releases.

The Pages workflow publishes the generated directory when the site changes
and after the release workflow succeeds. Its source is the default branch.
The optional [Cast receiver](../docs/CAST.md#kinora-web-receiver) is built under
`/cast/`. Only that page loads the Google Cast SDK. The main site's assets
are local. The three cinematic backgrounds are original generated
illustrations. Screenshots come from `docs/images`. Inter is distributed under
the SIL Open Font License (see `assets/Inter-LICENSE.txt`).
