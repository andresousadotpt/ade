#!/usr/bin/env bash
# Makes the package for Ubuntu and Debian. docs/installed-app.md is the contract. It sends nothing anywhere.
#
#   scripts/package-linux.sh --version 0.1.0                 builds everything, and writes out/ade_0.1.0_amd64.deb
#   scripts/package-linux.sh --version 0.1.0 --out <folder>  writes it there
#   scripts/package-linux.sh --version 0.1.0 --no-build      with what `pnpm build` and `cargo build --release` made before
#   scripts/package-linux.sh --version 0.1.0 --fast          without making it small, for tests
set -euo pipefail
cd "$(dirname "$0")/.."

[ "$(uname)" = Linux ] || { echo "This makes a package for Linux, on Linux" >&2; exit 1; }
version= out=out build=yes small=(-Zxz)
while [ $# -gt 0 ]; do
  case $1 in
    --version) version=$2; shift ;;
    --out) out=$2; shift ;;
    --no-build) build= ;;
    --fast) small=(-Znone) ;;
    *) echo "Unknown option $1" >&2; exit 2 ;;
  esac
  shift
done
[[ $version =~ ^(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})\.(0|[1-9][0-9]{0,5})$ ]] || { echo "Say which version it is, such as --version 0.1.0" >&2; exit 2; }
program=target/release/ade-daemon
if [ -n "$build" ]; then
  # Files from before would get into the package.
  rm -rf apps/desktop/dist
  pnpm build
  # Otherwise the program names the folders of whoever builds it. In a folder of its own, because the other builds have no such rule.
  cargo=${CARGO_HOME:-$HOME/.cargo}
  rust=$(rustc --print sysroot)
  RUSTFLAGS="--remap-path-prefix=$PWD=/ade --remap-path-prefix=$cargo=/cargo --remap-path-prefix=$rust=/rust" \
    CFLAGS="-ffile-prefix-map=$PWD=/ade -ffile-prefix-map=$cargo=/cargo" \
    cargo build --release --bin ade-daemon --target-dir target/package
  program=target/package/release/ade-daemon
fi
if [ "${small[0]}" != -Znone ] && grep -qF "$HOME" "$program"; then
  echo "$program names the home folder $HOME. Leave --no-build out. When it still does, the linker of this computer puts it there" >&2
  exit 1
fi
strange=$(find apps/desktop/dist packages/ui/dist packages/ui/phone/dist ! -type d ! \( -type f \( -name '*.js' -o -name '*.cjs' -o -name '*.css' -o -name '*.html' -o -name '*.webp' -o -name '*.png' -o -name '*.svg' -o -name '*.webmanifest' \) \))
[ -z "$strange" ] || { echo "These don't belong into the package: $strange" >&2; exit 1; }

electron=$(dirname "$(cd apps/desktop && node --print 'require("electron")')")
processor=$(dpkg --print-architecture)
mkdir -p "$out"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/root
to=$root/opt/ADE
app=$to/resources/app
umask 022
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/doc/ade" "$to" "$to/resources/bin"

# Electron, with its licences. The words of its own menus are English, as everything in ADE.
cp -a "$electron/." "$to/"
mv "$to/electron" "$to/ade"
rm -rf "$to/resources/default_app.asar"
find "$to/locales" -type f ! -name 'en-US*' -delete

# The app finds its parts as in the source code.
mkdir -p "$app/apps/desktop" "$app/packages/ui/phone"
cp -r apps/desktop/dist "$app/apps/desktop/dist"
cp -r packages/ui/dist "$app/packages/ui/dist"
cp -r packages/ui/phone/dist "$app/packages/ui/phone/dist"
printf '{"name":"ade","productName":"ADE","desktopName":"ade.desktop","version":"%s","license":"MIT","type":"module","main":"apps/desktop/dist/main.js"}\n' "$version" >"$app/package.json"
# Where newer versions are. Without such a place, ADE looks nowhere.
place=$({ git remote get-url origin 2>/dev/null || true; } | sed -nE 's#^(git@github\.com:|ssh://git@github\.com/|https://([^/@]*@)?github\.com/)([A-Za-z0-9-]+/[A-Za-z0-9._-]+)$#\3#p')
place=${place%.git}
if [ -n "$place" ]; then printf '{"releases":"%s"}\n' "$place"; else echo '{}'; fi >"$app/build.json"
install -m 755 "$program" "$to/resources/bin/ade-daemon"

ln -s /opt/ADE/ade "$root/usr/bin/ade"
cp packaging/linux/ade.desktop "$root/usr/share/applications/"
for size in 192 512; do
  icons=$root/usr/share/icons/hicolor/${size}x$size/apps
  mkdir -p "$icons"
  cp "packages/ui/phone/public/icon-$size.png" "$icons/ade.png"
done
node scripts/licences.ts >"$root/usr/share/doc/ade/copyright"

find "$root" -type d -exec chmod 755 {} +
find "$root" -type f -perm /111 -exec chmod 755 {} +
find "$root" -type f ! -perm /111 -exec chmod 644 {} +
# Chromium needs it to lock up its pages where the system doesn't let a program do that itself.
chmod 4755 "$to/chrome-sandbox"

# The system must have at least what the server was built with.
glibc=$(grep -ao 'GLIBC_2\.[0-9]*' "$program" | sort -uV | tail -1)
cat >"$root/DEBIAN/control" <<END
Package: ade
Version: $version
Architecture: $processor
Maintainer: The people of ADE <nobody@localhost>
Installed-Size: $(du -sk "$root" | cut -f1)
Depends: libc6 (>= ${glibc#GLIBC_}), libgcc-s1, git, xdg-utils, libgtk-3-0t64 | libgtk-3-0, libnss3, libasound2t64 | libasound2, libgbm1, libxss1, libxtst6, libnotify4
Section: devel
Priority: optional
Description: Runs coding agents on your own computers
 ADE starts coding agents on this computer, shows what they do, and asks you
 before they do something that needs a yes.
END

file=$out/ade_${version}_$processor.deb
dpkg-deb --root-owner-group "${small[@]}" --build "$root" "$file" >/dev/null
echo "$file"
