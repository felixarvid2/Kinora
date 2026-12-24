#!/usr/bin/env bash
# Copies the Open Streams plugin from a checkout of kinora-plugins into Kinora,
# which has it inside. See plugins/open-streams/README.md.
#
#   scripts/update-open-streams.sh <kinora-plugins>
set -euo pipefail
from=${1:?usage: scripts/update-open-streams.sh <kinora-plugins>}
source="$from/plugins/open-streams"
target="$(cd "$(dirname "$0")/.." && pwd)/plugins/open-streams"
if [ -n "$(git -C "$from" status --porcelain -- plugins/open-streams)" ]; then
  echo "$source has changes that are not committed" >&2
  exit 1
fi
cp "$source/plugin.js" "$source/kinora-plugin.toml" "$target/"
commit=$(git -C "$from" rev-parse HEAD)
sed -i.bak "s/^Taken from commit .*/Taken from commit \`$commit\`./" "$target/README.md"
rm "$target/README.md.bak"
echo "Open Streams $(sed -n 's/^version = "\(.*\)"/\1/p' "$target/kinora-plugin.toml") from $commit"
