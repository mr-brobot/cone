#!/usr/bin/env nix-shell
#! nix-shell -i bash
#! nix-shell -p kmod wireshark-cli
#! nix-shell -I nixpkgs=https://github.com/NixOS/nixpkgs/archive/f20cd90e28fe0403873f473b29e42662cd86e8c4.tar.gz

# Capture Corsair ONE Pro USB bus.
set -euo pipefail

DURATION=${DURATION:-300}
INTERFACE=${INTERFACE:-usbmon1}

OUT=${OUT:-$(pwd)/scratch/evidence/usbmon-$(date +%Y%m%d-%H%M%S).pcap}
mkdir -p "$(dirname -- "$OUT")"
OUT=$(realpath -m -- "$OUT")

if ! lsmod | grep -q '^usbmon '; then
  echo "load usbmon kernel module" >&2
  sudo modprobe usbmon
fi

echo "capturing $INTERFACE for $DURATION seconds to temporary file $TMPCAP" >&2
TSHARK=$(command -v tshark)
TMPCAP=$(mktemp --dry-run --tmpdir=/tmp --suffix=.pcap)
sudo "$TSHARK" -i "$INTERFACE" -w "$TMPCAP" -a "duration:$DURATION"

echo "copying capture to $OUT" >&2
sudo cat "$TMPCAP" > "$OUT"

