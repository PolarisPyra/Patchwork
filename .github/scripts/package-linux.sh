#!/usr/bin/env bash
set -euo pipefail
out=$PWD/target/release
version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-nightly\.[0-9]+\.[0-9]+|-pre\.[0-9]+)?$ ]]
# deb, rpm and pacman sort a version with ~ below the same one without, as semver sorts a
# prerelease below its release, and none of them allows - in a version.
package_version=${version/-/\~}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/archive"
cp -r "$out/Patchwork.AppDir/usr/bin" "$stage/archive/"
cp assets/logo.png LICENSE "$stage/archive/"
install -m755 site/install.sh "$stage/archive/launcher"
sed 's/@EXEC@/patchwork/' packaging/patchwork.desktop > "$stage/archive/patchwork.desktop"
echo "$version" > "$stage/archive/version"
archive=$out/Patchwork_amd64.tar.xz
build_archive() {
  XZ_OPT="-T0" tar -C "$stage/archive" -cJf "$archive" .
  sed -e "s/@VERSION@/$package_version/" -e "s/@SHA256@/$(sha256sum < "$archive" | cut -d' ' -f1)/" packaging/PKGBUILD.in > "$out/PKGBUILD"
}

if [[ ${1:-} == --archive-only ]]; then
  build_archive
  exit 0
fi

prefix=$stage/usr
mkdir -p "$prefix"
cp -r "$stage/archive/bin" "$prefix/"
install -Dm644 LICENSE "$prefix/share/doc/patchwork-ade/copyright"
install -Dm644 assets/logo.png "$prefix/share/icons/hicolor/512x512/apps/dev.patchwork.ade.png"
install -Dm644 "$stage/archive/patchwork.desktop" "$prefix/share/applications/dev.patchwork.ade.desktop"

mkdir -p "$stage/deb/DEBIAN"
cp -r "$prefix" "$stage/deb/usr"
cat > "$stage/deb/DEBIAN/control" <<CONTROL
Package: patchwork-ade
Version: $package_version
Architecture: amd64
Maintainer: PolarisPyra <PolarisPyra@users.noreply.github.com>
Depends: libc6 (>= 2.35), libasound2, libdbus-1-3, libfontconfig1, libwayland-client0, libxcb1, libxkbcommon-x11-0
Description: Patchwork agentic development environment
CONTROL

cat > "$stage/package.spec" <<SPEC
Name: patchwork-ade
Version: $package_version
Release: 1
Summary: Patchwork agentic development environment
License: MIT
%global __os_install_post %{nil}
%description
Patchwork agentic development environment
%install
mkdir -p %{buildroot}
cp -r "$prefix" %{buildroot}/
%files
/usr/bin/*
/usr/share/doc/patchwork-ade
/usr/share/applications/*.desktop
/usr/share/icons/hicolor/512x512/apps/*.png
SPEC

mkdir -p "$stage/app/var"
cp -r "$prefix" "$stage/app/files"
cat > "$stage/app/metadata" <<META
[Application]
name=dev.patchwork.ade
runtime=org.freedesktop.Platform/x86_64/25.08
sdk=org.freedesktop.Sdk/x86_64/25.08
META

# Build all four Linux formats in parallel; each writes to its own staging directory.
pids=()
build_archive &
pids+=($!)
dpkg-deb --root-owner-group --build "$stage/deb" "$out/Patchwork_amd64.deb" &
pids+=($!)
(
  rpmbuild -bb --define "_topdir $stage/rpm" "$stage/package.spec"
  cp "$stage"/rpm/RPMS/x86_64/*.rpm "$out/Patchwork_x86_64.rpm"
) &
pids+=($!)
(
  flatpak build-finish --command=patchwork --socket=wayland --socket=fallback-x11 --share=ipc \
      --share=network --device=dri --socket=pulseaudio --filesystem=home "$stage/app"
  flatpak build-export "$stage/repo" "$stage/app"
  flatpak build-bundle "$stage/repo" "$out/Patchwork_x86_64.flatpak" dev.patchwork.ade
) &
pids+=($!)

failed=0
for pid in "${pids[@]}"; do
  wait "$pid" || failed=1
done
exit "$failed"
