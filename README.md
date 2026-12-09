# Corsair ONE Pro AIO Cooling Controller

Native Linux control for the CORSAIR ONE PRO a200 AIO cooling controller (USB HID `1b1c:0c14`).

> [!WARNING]
> This is an experimental system.

## Controller

The controller runs as a daemon and is accessible via the `cone` CLI.

```sh
cone status [--format text|json]
cone events [--format text|json]                 # latest event
cone events --watch [--format text|json]         # stream events
cone apply --mode adaptive [--format text|json]  # adaptive watchdog control
cone apply --mode fixed [--format text|json]     # write fixed 40% once, then no routine writes
```

## Installation

Run the install script from repository root:

```sh
make install
```

> [!NOTE]
> The script will prompt for `sudo` login to configure the system service and access control.

The script installs binaries, the systemd unit, and the udev rule.
It also creates the `cone` system user and group that controls access to the controller and the `hidraw` device.
To grant your user access to the control API:

```sh
sudo usermod -aG cone "$USER"
exec su - "$USER" # re-login for current terminal session to apply updated group membership
```

Monitor the service using `systemctl` and `journalctl`:

```sh
systemctl status cone
journalctl --unit cone --boot
```
