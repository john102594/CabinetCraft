#!/usr/bin/env bash
# Print the Homebrew formula for a release: homebrew-formula.sh <version> <dir with release archives>
set -euo pipefail
version="${1#v}"
dir="$2"
base="https://github.com/john102594/CabinetCraft-releases/releases/download/v${version}"
sum() { sha256sum "$dir/cabinetcraft-$1.tar.gz" | cut -d' ' -f1; }
cat <<RUBY
class CabinetCraft < Formula
  desc "Cabinet furniture design: parts, sheet cutting, drilling, drawings"
  homepage "https://github.com/john102594/CabinetCraft"
  version "${version}"
  license "MIT"

  on_macos do
    on_arm do
      url "${base}/cabinetcraft-macos-arm64.tar.gz"
      sha256 "$(sum macos-arm64)"
    end
    on_intel do
      url "${base}/cabinetcraft-macos-x86_64.tar.gz"
      sha256 "$(sum macos-x86_64)"
    end
  end

  on_linux do
    on_intel do
      url "${base}/cabinetcraft-linux-x86_64.tar.gz"
      sha256 "$(sum linux-x86_64)"
    end
  end

  def install
    bin.install "cabinetcraft", "cabinetcraft-render"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/cabinetcraft --version")
  end
end
RUBY
