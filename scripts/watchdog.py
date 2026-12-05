#!/usr/bin/env nix-shell
#! nix-shell -i python3 --pure
#! nix-shell -p python3 python3Packages.hidapi python3Packages.liquidctl
#! nix-shell -I nixpkgs=https://github.com/NixOS/nixpkgs/archive/f20cd90e28fe0403873f473b29e42662cd86e8c4.tar.gz
"""Verify repeated 0x03 commands prevent CORSAIR ONE fan fallback.

Experimental: sends cooling writes.
Sequence:
- mode 0x02 100% for 30s
- mode 0x03 100% every 5s for 180s
- no cooling writes for 180s
- restore mode 0x02 100% on exit
"""

import datetime
from pathlib import Path
import time

import hid
from liquidctl.driver.hydro_platinum import (
    HydroPlatinum,
    _CMD_GET_STATUS,
    _FEATURE_COOLING,
    _REPORT_LENGTH,
)
from liquidctl.driver.usb import HidapiDevice
from liquidctl.util import mkCrcFun

OUTPUT = Path(__file__).resolve().parent.parent / "evidence" / "mode03-keepalive.log"
COOLANT_ABORT_C = 62.0
LOG_FILE = None


def u16le(buf, offset):
    return buf[offset] | buf[offset + 1] << 8


def command(dev, mode=0x02, duty=100):
    data = bytearray([0xFF] * 60)
    data[:9] = bytes.fromhex("1400ff05ffffffffff")
    data[8] = mode
    data[13] = round(duty * 255 / 100)
    data[20] = 0xFF  # Leave both pumps unchanged; never store to EEPROM.
    data[27] = 0xFF
    buf = bytearray(_REPORT_LENGTH + 1)
    buf[1:4] = bytes((0x3F, next(dev._sequence) << 3 | _FEATURE_COOLING, 0x14))
    buf[4 : 4 + len(data)] = data
    buf[-1] = mkCrcFun("crc-8")(buf[2:-1])
    dev.device.clear_enqueued_reports()
    dev.device.write(buf)
    response = bytes(dev.device.read(_REPORT_LENGTH))
    if len(response) != 64 or mkCrcFun("crc-8")(response[1:]):
        raise RuntimeError("Invalid cooling-write response")


def status(dev, phase):
    res = dev._send_command(_FEATURE_COOLING, _CMD_GET_STATUS)
    if len(res) != 64 or mkCrcFun("crc-8")(res[1:]) or res[2] != 0x10:
        raise ValueError("Invalid status response")
    cpu = res[8] + res[7] / 255
    gpu = int(u16le(res, 49) / 25.6 + 0.5) / 10
    log(
        f"{time.monotonic():.3f} {datetime.datetime.now():%H:%M:%S} {phase} "
        f"cpu={cpu:.2f}C gpu={gpu:.1f}C fan={u16le(res, 15)}rpm "
        f"cpu_pump={u16le(res, 29)}rpm gpu_pump={u16le(res, 22)}rpm"
    )
    if max(cpu, gpu) >= COOLANT_ABORT_C:
        raise RuntimeError(f"Coolant reached {COOLANT_ABORT_C}C")


def log(message):
    print(message, flush=True)
    if LOG_FILE:
        print(message, file=LOG_FILE, flush=True)


def main():
    devices = list(hid.enumerate(0x1B1C, 0x0C14))
    if len(devices) != 1:
        raise SystemExit("Expected one controller; stop Windows USB passthrough first")
    dev = HydroPlatinum(
        HidapiDevice(hid, devices[0]), "corsair-one-0c14", fan_count=1, fan_leds=0
    )
    dev.connect()
    start = time.monotonic()
    try:
        command(dev)
        log(f"{time.monotonic() - start:.3f} WROTE mode=0x02 duty=100")
        while time.monotonic() - start < 30:
            status(dev, "BASELINE_MODE02")
            time.sleep(2)
        while time.monotonic() - start < 210:
            command(dev, mode=0x03)
            log(f"{time.monotonic() - start:.3f} WROTE mode=0x03 duty=100")
            for _ in range(2):
                time.sleep(2)
                status(dev, "REPEATING_MODE03")
            time.sleep(1)
        while time.monotonic() - start < 390:
            status(dev, "STOPPED_MODE03")
            time.sleep(2)
    finally:
        try:
            command(dev)
            log(f"{time.monotonic() - start:.3f} RESTORED mode=0x02 duty=100")
            status(dev, "RESTORED_MODE02")
        finally:
            dev.disconnect()


if __name__ == "__main__":
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    with OUTPUT.open("w") as LOG_FILE:
        try:
            main()
        finally:
            print(f"Log: {OUTPUT}", flush=True)
