# Corsair ONE Pro AIO Cooling Controller

Native Linux control for the CORSAIR ONE PRO a200 AIO cooling controller (USB HID `1b1c:0c14`).
This is an experimental hardware-control system.

## Controller

The controller runs as a daemon and is accessible via the `cone` CLI.

```sh
cone status [--json]
cone events [--json]                 # latest event
cone events --watch [--json]         # stream events
cone apply --mode adaptive [--json]  # adaptive watchdog control
cone apply --mode fixed [--json]     # write fixed 40% once, then no routine writes
```

### Installation

The supplied files are templates until validated on the target host:

```sh
sudo groupadd --system cone
sudo useradd --system --gid cone --home-dir /nonexistent --shell /usr/sbin/nologin cone
sudo usermod -aG cone "$USER"       # log out/in or start a new login session
sudo install -Dm755 target/release/coned /usr/bin/coned
sudo install -Dm755 target/release/cone /usr/bin/cone
sudo install -Dm644 packaging/systemd/cone.service /etc/systemd/system/cone.service
sudo install -Dm644 packaging/udev/70-cone.rules /etc/udev/rules.d/70-cone.rules
sudo udevadm control --reload-rules
sudo udevadm trigger --subsystem-match=hidraw --action=change
sudo systemctl daemon-reload
sudo systemctl enable --now cone.service
```

Check `systemctl status cone` and `journalctl -u cone` before relying on cooling.
The udev rule grants only the `cone` group access to the matching `hidraw` device.
Root and users with `cone` as an effective or supplementary group can use the API;
reconnect the CLI after group changes.
The service runs without a systemd watchdog initially:
blindly sending keepalives would not demonstrate healthy HID control.

For a different installation prefix, adjust `ExecStart=` and install paths accordingly.
Do not add `PrivateDevices=yes`, which would hide the controller.
