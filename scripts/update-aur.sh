#!/usr/bin/env bash
# Refresh packaging/aur/PKGBUILD and .SRCINFO for a published release.
#
#   scripts/update-aur.sh <tag-or-version> <SHA256SUMS> [aur-dir]
#
# SHA256SUMS is the asset attached to the GitHub release by release.yml.
set -euo pipefail

version="${1#v}"
sums="${2:?usage: update-aur.sh <tag-or-version> <SHA256SUMS> [aur-dir]}"
dir="${3:-packaging/aur}"
pkgbuild="${dir}/PKGBUILD"

[ -n "${version}" ] || { echo "missing release version" >&2; exit 1; }
[ -f "${pkgbuild}" ] || { echo "missing ${pkgbuild}" >&2; exit 1; }
[ -f "${sums}" ] || { echo "missing ${sums}" >&2; exit 1; }

amd64="$(awk -v f="whatRust_${version}_amd64.AppImage" '$2 == f { print $1; exit }' "${sums}")"
aarch64="$(awk -v f="whatRust_${version}_aarch64.AppImage" '$2 == f { print $1; exit }' "${sums}")"

if [ -z "${amd64}" ] || [ -z "${aarch64}" ]; then
  echo "SHA256SUMS has no AppImage assets for v${version}" >&2
  exit 1
fi

tmp="$(mktemp)"
trap 'rm -f "${tmp}"' EXIT
sed -E \
  -e "s/^pkgver=.*/pkgver=${version}/" \
  -e "s/^pkgrel=.*/pkgrel=1/" \
  -e "s/^sha256sums_x86_64=.*/sha256sums_x86_64=('${amd64}')/" \
  -e "s/^sha256sums_aarch64=.*/sha256sums_aarch64=('${aarch64}')/" \
  "${pkgbuild}" > "${tmp}"
mv "${tmp}" "${pkgbuild}"
trap - EXIT

if command -v makepkg >/dev/null 2>&1; then
  (cd "${dir}" && makepkg --printsrcinfo > .SRCINFO)
else
  cat > "${dir}/.SRCINFO" <<EOF
pkgbase = whatrust-bin
	pkgdesc = WhatsApp desktop client built with Tauri and Rust
	pkgver = ${version}
	pkgrel = 1
	url = https://github.com/karem505/whatRust
	arch = x86_64
	arch = aarch64
	license = MIT
	depends = gtk3
	depends = webkit2gtk-4.1
	depends = libayatana-appindicator
	depends = libsecret
	provides = whatrust
	provides = whatRust
	conflicts = whatrust
	conflicts = whatRust
	options = !strip
	source_x86_64 = whatRust_${version}_amd64.AppImage::https://github.com/karem505/whatRust/releases/download/v${version}/whatRust_${version}_amd64.AppImage
	sha256sums_x86_64 = ${amd64}
	source_aarch64 = whatRust_${version}_aarch64.AppImage::https://github.com/karem505/whatRust/releases/download/v${version}/whatRust_${version}_aarch64.AppImage
	sha256sums_aarch64 = ${aarch64}

pkgname = whatrust-bin
EOF
fi

echo "Updated ${pkgbuild} and ${dir}/.SRCINFO for v${version}"
