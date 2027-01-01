#!/usr/bin/env bash
# Build on Ubuntu 24.04 amd64, the oldest supported Linux release.
set -euo pipefail
export LC_ALL=C

die() {
    printf '%s\n' "$*" >&2
    exit 1
}

if [[ $# -ne 3 ]]; then
    printf 'Usage: bash %s EXECUTABLE OUT_DIR NOTICES_DIR\n' "$0" >&2
    exit 2
fi

executable=$1
notices=$3/THIRD-PARTY-NOTICES.txt
inventory=$3/THIRD-PARTY.csv
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.." && pwd -P)
version=$(sed -nE '/^\[package\][[:space:]]*$/,/^\[/s/^[[:blank:]]*version[[:blank:]]*=[[:blank:]]*"([0-9]+\.[0-9]+\.[0-9]+)"[[:space:]]*$/\1/p' "$root/Cargo.toml")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die 'Expected a numeric major.minor.patch version in Cargo.toml.'
[[ -f $executable && -x $executable ]] || die "Expected an executable file at $executable."
[[ -f $notices && -s $notices && -f $inventory && -s $inventory ]] || die "Expected both third-party notice files in $3."
IFS= read -r notice_header < "$notices"
if [[ ${notice_header%$'\r'} != "TEM $version - Third-party notices for x86_64-unknown-linux-gnu" ]] ||
    ! grep -Eq 'Packages missing license text  0[[:space:]]*$' "$notices"; then
    die 'Regenerate matching Linux amd64 third-party notices before packaging.'
fi

[[ $(uname -s) == Linux ]] || die 'Build the .deb on Ubuntu 24.04 amd64.'
for tool in dpkg dpkg-deb dpkg-shlibdeps readelf; do
    command -v "$tool" >/dev/null || die "Required tool not found: $tool. Install dpkg-dev and binutils."
done
[[ $(dpkg --print-architecture) == amd64 ]] || die 'Build the .deb on an amd64 system.'
elf_header=$(readelf -hW -- "$executable") || die 'Expected an amd64 ELF executable.'
program_headers=$(readelf -lW -- "$executable") || die 'Unable to inspect the ELF program headers.'
if ! grep -Eq 'Machine:[[:blank:]]+Advanced Micro Devices X86-64$' <<< "$elf_header" ||
    ! grep -Fq '[Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]' <<< "$program_headers"; then
    die 'Expected an amd64 Linux executable linked against glibc.'
fi

mkdir -p -- "$2"
output_dir=$(cd -- "$2" && pwd -P)
work_dir=$(mktemp -d "$output_dir/.tem-deb.XXXXXXXX")
trap 'rm -rf -- "$work_dir"' EXIT
package_dir=$work_dir/package
app_id=io.github.teiny.tem
install -D -m 0755 -- "$executable" "$package_dir/usr/bin/tem"
install -D -m 0644 -- "$root/packaging/linux/$app_id.desktop" "$package_dir/usr/share/applications/$app_id.desktop"
install -D -m 0644 -- "$root/assets/brand/tem-compact.svg" "$package_dir/usr/share/icons/hicolor/scalable/apps/$app_id.svg"
install -D -m 0644 -- "$root/LICENSE" "$package_dir/usr/share/doc/tem/copyright"
install -m 0644 -- "$notices" "$inventory" "$package_dir/usr/share/doc/tem/"

# dpkg-shlibdeps reads the source package control file even when writing to stdout.
mkdir -p -- "$work_dir/debian"
install -d -m 0755 -- "$package_dir/DEBIAN"
maintainer='TEM maintainers <58910855+teiny@users.noreply.github.com>'
cat > "$work_dir/debian/control" <<EOF
Source: tem
Section: utils
Priority: optional
Maintainer: $maintainer

Package: tem
Architecture: amd64
Description: TEM desktop terminal
EOF
linked=$(cd -- "$work_dir" && dpkg-shlibdeps -O package/usr/bin/tem)
[[ $linked == shlibs:Depends=?* && $linked != *$'\n'* ]] || die 'Unable to determine linked library dependencies.'

# GPUI loads EGL, Vulkan and Wayland libraries at runtime. The portal supplies file dialogs.
cat > "$package_dir/DEBIAN/control" <<EOF
Package: tem
Version: $version
Architecture: amd64
Section: utils
Priority: optional
Maintainer: $maintainer
Depends: ${linked#shlibs:Depends=}, libegl1, libvulkan1, libwayland-client0, libwayland-cursor0, xdg-desktop-portal
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-desktop-portal-gnome | xdg-desktop-portal-backend
Homepage: https://github.com/teiny/TEM
Description: Desktop terminal with SSH and SFTP
 TEM provides local terminals, SSH sessions, and SFTP file transfers.
EOF

archive=TEM-$version-linux-amd64.deb
dpkg-deb --root-owner-group --build "$package_dir" "$work_dir/$archive" >&2
mv -fT -- "$work_dir/$archive" "$output_dir/$archive"
printf '%s\n' "$output_dir/$archive"
