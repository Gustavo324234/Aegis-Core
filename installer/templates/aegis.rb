# Homebrew formula template for Aegis OS (update version and sha256 on each release)
class AegisOs < Formula
  desc "Single Rust binary AI router (/v1) and encrypted multi-user assistant"
  homepage "https://aegis.orioncrea.com/"
  version "0.4.0"
  license "AGPL-3.0-only"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/Gustavo324234/Aegis-Core/releases/download/v#{version}/ank-server-macos-arm64.zip"
      sha256 "REPLACE_WITH_MACOS_ARM64_SHA256"
    else
      url "https://github.com/Gustavo324234/Aegis-Core/releases/download/v#{version}/ank-server-macos-x86_64.zip"
      sha256 "REPLACE_WITH_MACOS_X86_64_SHA256"
    end
  end

  def install
    if Hardware::CPU.arm?
      bin.install "ank-server-macos-arm64" => "ank-server"
      bin.install "ank-cli-macos-arm64" => "ank-cli"
    else
      bin.install "ank-server-macos-x86_64" => "ank-server"
      bin.install "ank-cli-macos-x86_64" => "ank-cli"
    end
  end

  test do
    assert_match "Aegis Core", shell_output("#{bin}/ank-server --version")
  end
end
