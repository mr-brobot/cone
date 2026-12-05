# Contributing

## Development

Development tools are managed by Nix.

```sh
nix-shell --run 'cargo test --workspace'
nix-shell --run 'cargo run -p coned -- --socket /tmp/cone.sock'
nix-shell --run 'cargo run -p cone -- --socket /tmp/cone.sock status'
```

The daemon requires the physical device and its permissions.
A dedicated `cone` group is used by default.
To run without a `cone` group in development, pass `--group "$(id -gn)"` to `coned`.

The daemon logs to journald when available and otherwise to stderr;
`RUST_LOG` controls filtering (default `info`).

## Debugging

Tool dependencies are managed with Nix:

```sh
nix-shell
python tools/read_sensors.py --samples 30
python tools/set_fixed_duty.py --duty 50 --send --monitor-seconds 180
```

Capture USB traffic and analyze it offline:

```sh
DURATION=300 ./scripts/capture-usb.sh
nix-shell --run 'python tools/parse_capture.py evidence/example.pcap'
```

The capture script requests sudo for usbmon and tshark.
Raw captures can contain other USB traffic and are not committed by default.
Use `--bus` and `--device` to restrict analysis to the cooling controller.
