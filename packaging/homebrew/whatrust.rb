cask "whatrust" do
  version "0.7.1"
  sha256 arm:   "2fa2ed943fecc92a47a57a1172981d9d4148a8fbf2360936bcd65a5d72b1183b",
         intel: "e2f2c10acb57aa13f4356629fc575e94e6860b2139f1eb4230a75b34ba54429d"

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
