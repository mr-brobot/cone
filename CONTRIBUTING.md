# Contributing

## Development

```sh
make build
make check
make test
make ci     # build + check + test
```

The daemon requires access to the the physical device.
By default, a dedicated `cone` group is used for device access control.
It is possible to run without a `cone` group in development:

```sh
nix-shell
cargo run -p coned -- --socket /tmp/cone.sock --group "$(id -gn)"
cargo run -p cone -- --socket /tmp/cone.sock status
```

## Debugging

Debugging dependencies are managed with Nix:

```sh
nix-shell
python tools/read_sensors.py --samples 30
python tools/set_fixed_duty.py --duty 50 --send --monitor-seconds 180
```

Capture USB traffic for offline analysis:

```sh
DURATION=300 ./scripts/capture-usb.sh
nix-shell --run 'python tools/parse_capture.py evidence/example.pcap'
```

The capture script requests sudo for `usbmon` and `tshark`.
Raw captures can contain other USB traffic.
Use `--bus` and `--device` to restrict analysis to the cooling controller.
