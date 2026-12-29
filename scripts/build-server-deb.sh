#!/usr/bin/env bash
# Package the same locked workspace revision as the desktop and ARM builds.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(dpkg --print-architecture)" == amd64 ]] || { echo "Build on amd64 Linux" >&2; exit 1; }
version=$(cargo metadata --locked --format-version 1 --no-deps | python3 -c '
import json, sys
print(next(p["version"] for p in json.load(sys.stdin)["packages"] if p["name"] == "kinora-server"))')
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]?)?$ ]]
# Debian sorts ~rc before the final release.
version=${version/-rc./\~rc.}
cargo build --locked --release -p kinora-server
target="${CARGO_TARGET_DIR:-target}/release"
dest="$target/bundle/server"
mkdir -p "$dest"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/source"
cp -R packaging/server/debian "$work/source/"
install -m 755 "$target/kinora-server" "$work/source/"
install -m 644 docs/LINUX_SERVER.md "$work/source/debian/README.Debian"
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}"
cat > "$work/source/debian/changelog" <<EOF
kinora-server ($version) unstable; urgency=medium

  * Kinora media server $version.

 -- Kinora contributors <felixarvid2@users.noreply.github.com>  $(date -Ru -d "@$SOURCE_DATE_EPOCH")
EOF
(cd "$work/source" && dpkg-buildpackage -b -us -uc)
install -m 644 "$work/kinora-server_${version}_amd64.deb" "$dest/"
sha256sum "$dest/kinora-server_${version}_amd64.deb"
