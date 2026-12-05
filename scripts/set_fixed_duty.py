#!/usr/bin/env python3
"""Send one nonpersistent CORSAIR ONE fixed-duty command; no pump/RGB changes."""

import argparse
import datetime
import subprocess
import time

import hid
from liquidctl.driver.hydro_platinum import (
    HydroPlatinum,
    _CMD_GET_STATUS,
    _CMD_SET_COOLING,
    _FEATURE_COOLING,
    _REPORT_LENGTH,
    _SET_COOLING_DATA_LENGTH,
    _SET_COOLING_DATA_PREFIX,
)
from liquidctl.driver.usb import HidapiDevice
from liquidctl.util import fraction_of_byte, mkCrcFun


def u16le(buf, offset):
    return buf[offset] | buf[offset + 1] << 8


def status(dev, label):
    res = dev._send_command(_FEATURE_COOLING, _CMD_GET_STATUS)
    if len(res) != 64 or mkCrcFun("crc-8")(res[1:]) or res[2] != 0x10:
        raise ValueError(f"Invalid status response: {res.hex()}")
    cpu = res[8] + res[7] / 255
    gpu = (int(u16le(res, 49) / 25.6 + 0.5)) / 10
    print(
        f"{datetime.datetime.now():%H:%M:%S} {label} cpu_liquid={cpu:.2f}C "
        f"fan={u16le(res, 15)}rpm cpu_pump={u16le(res, 29)}rpm "
        f"gpu_liquid={gpu:.1f}C gpu_pump={u16le(res, 22)}rpm",
        flush=True,
    )
    return cpu, gpu


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--duty", type=int, required=True, choices=range(1, 101), metavar="1-100"
    )
    parser.add_argument(
        "--send", action="store_true", help="required to write; default is dry-run"
    )
    parser.add_argument("--monitor-seconds", type=int, default=0)
    args = parser.parse_args()
    devices = list(hid.enumerate(0x1B1C, 0x0C14))
    if len(devices) != 1:
        raise SystemExit(f"Expected one cooling controller, found {len(devices)}")
    dev = HydroPlatinum(
        HidapiDevice(hid, devices[0]), "corsair-one-0c14", fan_count=1, fan_leds=0
    )
    dev.connect()
    try:
        status(dev, "BEFORE")
        data = bytearray([0xFF] * _SET_COOLING_DATA_LENGTH)
        data[: len(_SET_COOLING_DATA_PREFIX)] = _SET_COOLING_DATA_PREFIX
        data[8] = 0x02
        data[13] = fraction_of_byte(percentage=args.duty)
        assert data[20] == 0xFF and data[27] == 0xFF
        sequence = next(dev._sequence)
        buf = bytearray(_REPORT_LENGTH + 1)
        buf[1:4] = bytes((0x3F, sequence << 3 | _FEATURE_COOLING, _CMD_SET_COOLING))
        buf[4 : 4 + len(data)] = data
        buf[-1] = mkCrcFun("crc-8")(buf[2:-1])
        assert buf[12] == 0x02 and buf[17] == fraction_of_byte(percentage=args.duty)
        print(
            f"Fan mode=0x02 duty={args.duty}% encoded=0x{buf[17]:02x}; pumps unchanged; EEPROM disabled"
        )
        print(f"PACKET (without HID report ID): {buf[1:].hex()}")
        if not args.send:
            print("DRY RUN: no cooling write; rerun with --send only after review")
            return
        dev.device.clear_enqueued_reports()
        dev.device.write(buf)
        res = bytes(dev.device.read(_REPORT_LENGTH))
        if len(res) != 64 or mkCrcFun("crc-8")(res[1:]):
            raise RuntimeError("Invalid cooling-write response")
        print("WROTE ONCE", flush=True)
        deadline = time.monotonic() + args.monitor_seconds
        while time.monotonic() < deadline:
            time.sleep(2)
            try:
                cpu, gpu = status(dev, "AFTER")
                if max(cpu, gpu) >= 62:
                    raise RuntimeError("Coolant >=62C: manual intervention required")
            except Exception as error:
                print(f"ERROR {error}", flush=True)
    finally:
        dev.disconnect()


if __name__ == "__main__":
    main()
