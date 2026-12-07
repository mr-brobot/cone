#!/usr/bin/env nix-shell
#! nix-shell -i bash
#! nix-shell -p cargo rustc protobuf gcc pkg-config systemd
#! nix-shell -I nixpkgs=https://github.com/NixOS/nixpkgs/archive/f20cd90e28fe0403873f473b29e42662cd86e8c4.tar.gz

# Build and install the cooling daemon and CLI.
# Confugures the systemd unit and udev rule.
set -euo pipefail

if (( EUID == 0 )); then
    echo "run as a normal user from the repository root; the script uses sudo" >&2
    exit 1
fi
if [[ ! -f Cargo.toml || ! -f packaging/systemd/cone.service ]]; then
    echo "run from the Cone repository root" >&2
    exit 1
fi

cargo build --locked --release --package cone
cargo build --locked --release --package coned --features systemd

sudo getent group cone >/dev/null || sudo groupadd --system cone
if ! sudo getent passwd cone >/dev/null; then
    sudo useradd --system --gid cone --home-dir /nonexistent --shell /usr/sbin/nologin cone
fi

sudo install -Dm755 -o root -g root target/release/cone /usr/bin/cone
sudo install -Dm755 -o root -g root target/release/coned /usr/bin/coned
sudo install -Dm644 -o root -g root packaging/systemd/cone.service /etc/systemd/system/cone.service
sudo install -Dm644 -o root -g root packaging/udev/99-cone.rules /etc/udev/rules.d/99-cone.rules

sudo systemctl daemon-reload
sudo udevadm control --reload
sudo udevadm trigger --settle --action=change --subsystem-match=hidraw \
    --property-match=ID_VENDOR_ID=1b1c --property-match=ID_MODEL_ID=0c14

verify_service() {
    if ! sudo systemctl is-active --quiet cone.service; then
        echo "cone.service is not active; inspect 'systemctl status cone' and 'journalctl -u cone'" >&2
        exit 1
    fi
    sudo /usr/bin/cone status
}

if sudo systemctl is-active --quiet cone.service; then
    sudo systemctl restart cone.service
    verify_service
elif ! sudo systemctl is-enabled --quiet cone.service; then
    sudo systemctl enable --now cone.service
    verify_service
else
    echo "cone.service is enabled but stopped; leaving it stopped"
fi
