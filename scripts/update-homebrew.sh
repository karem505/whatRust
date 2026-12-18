#!/usr/bin/env bash
# Refresh packaging/homebrew/whatrust.rb for a published release.
#
#   scripts/update-homebrew.sh <tag-or-version> <SHA256SUMS> [cask-file]
#
# SHA256SUMS is the asset attached to the GitHub release by release.yml.
set -euo pipefail

version="${1#v}"
sums="${2:?usage: update-homebrew.sh <tag-or-version> <SHA256SUMS> [cask-file]}"
out="${3:-packaging/homebrew/whatrust.rb}"

[ -n "${version}" ] || { echo "missing release version" >&2; exit 1; }
[ -f "${sums}" ] || { echo "missing ${sums}" >&2; exit 1; }

arm="$(awk -v f="whatRust_${version}_aarch64.dmg" '$2 == f { print $1; exit }' "${sums}")"
intel="$(awk -v f="whatRust_${version}_x64.dmg" '$2 == f { print $1; exit }' "${sums}")"

if [ -z "${arm}" ] || [ -z "${intel}" ]; then
  echo "SHA256SUMS has no macOS .dmg assets for v${version}" >&2
  exit 1
fi

mkdir -p "$(dirname "${out}")"
cat > "${out}" <<EOF
cask "whatrust" do
  version "${version}"
  sha256 arm:   "${arm}",
         intel: "${intel}"

  on_arm do
    url "https://github.com/karem505/whatRust/releases/download/v#{version}/whatRust_#{version}_aarch64.dmg"
  end

  on_intel do
    url "https://github.com/karem505/whatRust/releases/download/v#{version}/whatRust_#{version}_x64.dmg"
  end

  name "whatRust"
  desc "WhatsApp desktop client built with Tauri and Rust"
  homepage "https://github.com/karem505/whatRust"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :monterey"

  app "whatRust.app"

  zap trash: [
    "~/Library/Application Support/com.karem.whatrust",
    "~/Library/Caches/com.karem.whatrust",
    "~/Library/Preferences/com.karem.whatrust.plist",
    "~/Library/Saved Application State/com.karem.whatrust.savedState",
    "~/Library/WebKit/com.karem.whatrust",
  ]
end
EOF

echo "Updated ${out} for v${version}"
