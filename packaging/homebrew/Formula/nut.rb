# typed: false
# frozen_string_literal: true

class Nut < Formula
  desc "Fast Nextcloud CLI file uploader and public share link generator"
  homepage "https://github.com/headhunter45/NextcloudUploadTool"
  version "0.2.1"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/headhunter45/NextcloudUploadTool/releases/download/v#{version}/nut-aarch64-apple-darwin.tar.gz"
      sha256 "f59d9a0751745715ffdea135bf7c3a146488977ed298a438b7cc023cd95245ca"
    else
      url "https://github.com/headhunter45/NextcloudUploadTool/releases/download/v#{version}/nut-x86_64-apple-darwin.tar.gz"
      sha256 "1d55c87684009c336da37e4cd739db6d739b7b41c7e0b88e70980e5e0e57f99b"
    end
  end

  on_linux do
    if Hardware::CPU.arm? && Hardware::CPU.is_64_bit?
      url "https://github.com/headhunter45/NextcloudUploadTool/releases/download/v#{version}/nut-aarch64-unknown-linux-musl.tar.gz"
      sha256 "77bf7ea5bc9fef98ecdf311e1a837ecc4743dfe57a1064161ecb9348689ed9e6"
    else
      url "https://github.com/headhunter45/NextcloudUploadTool/releases/download/v#{version}/nut-x86_64-unknown-linux-musl.tar.gz"
      sha256 "3313ebd8794316ca06c1effb2db56e991fdbcfba25f9fe14a25830c4fe65c655"
    end
  end

  def install
    bin.install "nut"
    generate_completions_from_executable(bin/"nut", "completions")
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/nut --version")
  end
end

