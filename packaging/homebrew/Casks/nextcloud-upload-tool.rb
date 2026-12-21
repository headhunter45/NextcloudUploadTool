cask "nextcloud-upload-tool" do
  version "0.2.1"

  # Only an Apple Silicon build of the desktop app is published.
  sha256 "4e5afc7dd551a3bbed344a893366d6a47cd5e1b4ddb483fdd010dde3f0f36975"
  url "https://github.com/headhunter45/NextcloudUploadTool/releases/download/v#{version}/Nextcloud.Upload.Tool_#{version}_aarch64.dmg"

  name "Nextcloud Upload Tool"
  desc "Desktop GUI and uploader for Nextcloud with instant share link generation"
  homepage "https://github.com/headhunter45/NextcloudUploadTool"

  depends_on arch: :arm64

  app "Nextcloud Upload Tool.app"

  zap trash: [
    "~/Library/Application Support/me.majinnaibu.nut",
    "~/Library/Caches/me.majinnaibu.nut",
    "~/Library/Preferences/me.majinnaibu.nut.plist",
    "~/Library/Saved Application State/me.majinnaibu.nut.savedState",
  ]
end

