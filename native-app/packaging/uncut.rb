cask "uncut" do
  version "{{version}}"
  sha256 "{{sha256}}"

  url "https://github.com/blazejkustra/uncut/releases/download/v#{version}/{{zip}}"
  name "Uncut"
  desc "AI-first video editor that works with Claude Code"
  homepage "https://uncut.video/"

  livecheck do
    url :url
    strategy :github_latest
  end

  auto_updates true
  depends_on arch: :arm64
  depends_on macos: :ventura

  app "Uncut.app"

  zap trash: [
    "~/Library/Application Support/Uncut",
    "~/Library/Caches/com.blazejkustra.uncut",
    "~/Library/HTTPStorages/com.blazejkustra.uncut",
    "~/Library/Preferences/com.blazejkustra.uncut.plist",
    "~/Library/Saved Application State/com.blazejkustra.uncut.savedState",
  ]
end
