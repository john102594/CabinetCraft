#!/usr/bin/env bash
# Print the Homebrew cask (macOS app with icon) for a release: homebrew-cask.sh <version> <dir with release archives>
set -euo pipefail
version="${1#v}"
dir="$2"
sum() { sha256sum "$dir/cabinetcraft-$1.tar.gz" | cut -d' ' -f1; }
cat <<RUBY
cask "cabinetcraft-app" do
  arch arm: "arm64", intel: "x86_64"

  version "${version}"
  sha256 arm:   "$(sum macos-arm64)",
         intel: "$(sum macos-x86_64)"

  url "https://github.com/john102594/CabinetCraft-releases/releases/download/v#{version}/cabinetcraft-macos-#{arch}.tar.gz"
  name "CabinetCraft"
  desc "Cabinet furniture design: parts, sheet cutting, drilling, drawings"
  homepage "https://github.com/john102594/CabinetCraft"

  depends_on macos: ">= :big_sur"

  app "cabinetcraft-macos-#{arch}/CabinetCraft.app"

  caveats <<~EOS
    CabinetCraft is not notarized by Apple yet. If macOS refuses to open it, run:
      xattr -dr com.apple.quarantine "#{appdir}/CabinetCraft.app"
  EOS
end
RUBY
