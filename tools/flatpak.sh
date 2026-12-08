#!/bin/sh
# Builds the Flatpak of MultiZilla (Linux). Needs flatpak-builder and the GNOME 50 runtime:
#   flatpak install flathub org.gnome.Platform//50 org.gnome.Sdk//50
# tools/flatpak.sh          builds and installs it for you: flatpak run org.itsafeature.MultiZilla
# tools/flatpak.sh bundle   MultiZilla.flatpak in the project folder, a single file to pass on
set -eu
cd "$(dirname "$0")/.."
root=$(pwd)
stage="$root/build/flatpak"
manifest=packaging/flatpak/org.itsafeature.MultiZilla.yml

# 1. The .deb, as Tauri builds it (TDLib linked in)
npm install --legacy-peer-deps --no-audit --no-fund --loglevel=error
npx tauri build --bundles deb
deb=$(ls -t "${CARGO_TARGET_DIR:-$root/src-tauri/target}"/release/bundle/deb/*.deb | head -n 1)

# 2. Next to it the C++ library TDLib uses (libc++, libc++abi, libunwind): the GNOME runtime
#    only has libstdc++
rm -rf "$stage"
mkdir -p "$stage/lib" "$stage/unpacked"
cp "$deb" "$stage/multizilla.deb"
(cd "$stage/unpacked" && ar x ../multizilla.deb && tar xf data.tar.*)
needs() { ldd "$@" | awk '/libc\+\+|libunwind/ { print $3 }' | sort -u; }
for lib in $(needs "$stage/unpacked/usr/bin/multizilla"); do cp -L "$lib" "$stage/lib/"; done
for lib in $(needs "$stage"/lib/*); do cp -L "$lib" "$stage/lib/"; done
rm -rf "$stage/unpacked"

# 3. The Flatpak
if [ "${1:-}" = bundle ]; then
  flatpak-builder --repo="$root/build/flatpak-repo" --force-clean "$root/build/flatpak-app" "$manifest"
  flatpak build-bundle "$root/build/flatpak-repo" MultiZilla.flatpak org.itsafeature.MultiZilla
  echo "Made MultiZilla.flatpak (install: flatpak install --user MultiZilla.flatpak)"
else
  flatpak-builder --user --install --force-clean "$root/build/flatpak-app" "$manifest"
  echo "Installed. Start: flatpak run org.itsafeature.MultiZilla"
fi
