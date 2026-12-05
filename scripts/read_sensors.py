#!/usr/bin/env python3
"""Read CORSAIR ONE 1b1c:0c14 cooling telemetry without changing settings."""

import argparse
import datetime
import time

import hid
from liquidctl.driver.hydro_platinum import (
    HydroPlatinum,
    _CMD_GET_STATUS,
    _FEATURE_COOLING,
)
from liquidctl.driver.usb import HidapiDevice
from liquidctl.util import mkCrcFun


def u16le(buf, offset):
    return buf[offset] | buf[offset + 1] << 8


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument(
        "--samples", type=int, default=30, help="0 means sample indefinitely"
    )
    parser.add_argument("--interval", type=float, default=2.0)
    args = parser.parse_args()
    devices = list(hid.enumerate(0x1B1C, 0x0C14))
    if len(devices) != 1:
        raise SystemExit(
            f"Expected one cooling controller, found {len(devices)}; stop USB passthrough first"
        )
    dev = HydroPlatinum(
        HidapiDevice(hid, devices[0]), "corsair-one-0c14", fan_count=1, fan_leds=0
    )
    dev.connect()
    count = 0
    try:
        while not args.samples or count < args.samples:
            try:
                res = dev._send_command(_FEATURE_COOLING, _CMD_GET_STATUS)
                if len(res) != 64 or mkCrcFun("crc-8")(res[1:]) or res[2] != 0x10:
                    raise ValueError(f"Invalid status response: {res.hex()}")
                cpu = res[8] + res[7] / 255
                gpu = (int(u16le(res, 49) / 25.6 + 0.5)) / 10
                print(
                    f"{datetime.datetime.now():%Y-%m-%dT%H:%M:%S} "
                    f"cpu_liquid={cpu:.2f}C fan={u16le(res, 15)}rpm "
                    f"cpu_pump={u16le(res, 29)}rpm gpu_liquid={gpu:.1f}C "
                    f"gpu_pump={u16le(res, 22)}rpm",
                    flush=True,
                )
            except Exception as error:
                print(
                    f"{datetime.datetime.now():%Y-%m-%dT%H:%M:%S} ERROR {error}",
                    flush=True,
                )
            count += 1
            if not args.samples or count < args.samples:
                time.sleep(args.interval)
    except KeyboardInterrupt:
        pass
    finally:
        dev.disconnect()


if __name__ == "__main__":
    main()
