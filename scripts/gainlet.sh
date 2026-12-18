#!/bin/zsh
# Build Gainlet.app and open it. Pass --no-open to only build.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
cargo build --release
target_dir=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
dest="$root/dist/Gainlet.app"
rm -rf "$dest"
mkdir -p "$dest/Contents/MacOS" "$dest/Contents/Resources"
cp "$target_dir/release/gainlet" "$dest/Contents/MacOS/gainlet"
cp "$root/packaging/Info.plist" "$dest/Contents/Info.plist"
cp "$root/packaging/AppIcon.icns" "$dest/Contents/Resources/AppIcon.icns"
cp "$root/packaging/MenuBarIcon.png" "$dest/Contents/Resources/MenuBarIcon.png"
chmod +x "$dest/Contents/MacOS/gainlet"
echo "Built $dest"
if [[ "${1:-}" != "--no-open" ]]; then
  open "$dest"
fi
