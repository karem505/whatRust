#!/usr/bin/env bash
# Refresh the WinGet manifests for a published release.
#
#   scripts/update-winget.sh <tag-or-version> <SHA256SUMS> [manifest-root]
#
# The manifests follow the microsoft/winget-pkgs layout:
#   manifests/k/Karem/whatRust/<version>/Karem.whatRust*.yaml
set -euo pipefail

version="${1#v}"
sums="${2:?usage: update-winget.sh <tag-or-version> <SHA256SUMS> [manifest-root]}"
root="${3:-packaging/winget/manifests}"

[ -n "${version}" ] || { echo "missing release version" >&2; exit 1; }
[ -f "${sums}" ] || { echo "missing ${sums}" >&2; exit 1; }

x64="$(awk -v f="whatRust_${version}_x64-setup.exe" '$2 == f { print $1; exit }' "${sums}")"
arm64="$(awk -v f="whatRust_${version}_arm64-setup.exe" '$2 == f { print $1; exit }' "${sums}")"

if [ -z "${x64}" ]; then
  echo "SHA256SUMS has no x64 Windows .exe installer for v${version}" >&2
  exit 1
fi

dir="${root}/k/Karem/whatRust/${version}"
rm -rf "${dir}"
mkdir -p "${dir}"

cat > "${dir}/Karem.whatRust.yaml" <<EOF
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.version.1.6.0.schema.json
PackageIdentifier: Karem.whatRust
PackageVersion: ${version}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
EOF

cat > "${dir}/Karem.whatRust.locale.en-US.yaml" <<EOF
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.defaultLocale.1.6.0.schema.json
PackageIdentifier: Karem.whatRust
PackageVersion: ${version}
PackageLocale: en-US
Publisher: Karem
PublisherUrl: https://github.com/karem505/whatRust
PublisherSupportUrl: https://github.com/karem505/whatRust/issues
Author: Karem
PackageName: whatRust
PackageUrl: https://github.com/karem505/whatRust
License: MIT
LicenseUrl: https://github.com/karem505/whatRust/blob/master/LICENSE
Copyright: Copyright (c) Karem
ShortDescription: WhatsApp desktop client built with Tauri and Rust
Description: A lightweight WhatsApp Web desktop client for Linux, Windows, and macOS built with Rust and Tauri.
Moniker: whatrust
Tags:
- whatsapp
- messaging
- chat
- tauri
- rust
ManifestType: defaultLocale
ManifestVersion: 1.6.0
EOF

cat > "${dir}/Karem.whatRust.installer.yaml" <<EOF
# yaml-language-server: \$schema=https://aka.ms/winget-manifest.installer.1.6.0.schema.json
PackageIdentifier: Karem.whatRust
PackageVersion: ${version}
InstallerType: nullsoft
Scope: user
InstallModes:
- interactive
- silent
- silentWithProgress
UpgradeBehavior: install
Installers:
- Architecture: x64
  InstallerUrl: https://github.com/karem505/whatRust/releases/download/v${version}/whatRust_${version}_x64-setup.exe
  InstallerSha256: ${x64}
  InstallerLocale: en-US
  Scope: user
EOF

if [ -n "${arm64}" ]; then
  cat >> "${dir}/Karem.whatRust.installer.yaml" <<EOF
- Architecture: arm64
  InstallerUrl: https://github.com/karem505/whatRust/releases/download/v${version}/whatRust_${version}_arm64-setup.exe
  InstallerSha256: ${arm64}
  InstallerLocale: en-US
  Scope: user
EOF
fi

cat >> "${dir}/Karem.whatRust.installer.yaml" <<EOF
ManifestType: installer
ManifestVersion: 1.6.0
EOF

echo "Updated WinGet manifests in ${dir} for v${version}"
