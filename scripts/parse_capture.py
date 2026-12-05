#!/usr/bin/env python3
"""Validate and summarize Corsair ONE HID traffic in a usbmon pcap."""
import argparse
import csv
import subprocess
import sys
from collections import Counter
from pathlib import Path

COOLING_PREFIX = bytes.fromhex('1400ff05ffffffffff')


def crc8(data):
    crc = 0
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = ((crc << 1) ^ 0x07) & 0xff if crc & 0x80 else (crc << 1) & 0xff
    return crc


def u16le(buf, offset):
    return buf[offset] | buf[offset + 1] << 8


def extract(pcap, field):
    result = subprocess.run([
        'tshark', '-r', str(pcap), '-Y', field, '-T', 'fields',
        '-e', 'frame.time_relative', '-e', 'usb.bus_id', '-e', 'usb.device_address', '-e', field,
    ], capture_output=True, text=True, check=True)
    for row in csv.reader(result.stdout.splitlines(), delimiter='\t'):
        if len(row) == 4:
            yield float(row[0]), int(row[1]), int(row[2]), bytes.fromhex(row[3].replace(':', ''))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('pcap', type=Path)
    parser.add_argument('--bus', type=int)
    parser.add_argument('--device', type=int)
    parser.add_argument('--telemetry', action='store_true', help='print each valid status sample')
    args = parser.parse_args()
    directions = {'outbound': 'usb.data_fragment', 'inbound': 'usbhid.data'}
    total = Counter()
    bad = Counter()
    writes = []
    telemetry = []
    for direction, field in directions.items():
        for timestamp, bus, device, packet in extract(args.pcap, field):
            if args.bus is not None and bus != args.bus or args.device is not None and device != args.device:
                continue
            if len(packet) != 64:
                continue
            total[direction] += 1
            if crc8(packet[1:]):
                bad[direction] += 1
                continue
            if direction == 'outbound' and packet[2] == 0x14:
                writes.append((timestamp, bus, device, packet))
            elif direction == 'inbound' and packet[2] == 0x10:
                telemetry.append((timestamp, packet))
                if args.telemetry:
                    print(f'{timestamp:.6f} cpu={packet[8] + packet[7] / 255:.2f}C '
                          f'fan={u16le(packet, 15)}rpm cpu_pump={u16le(packet, 29)}rpm '
                          f'gpu={(int(u16le(packet, 49) / 25.6 + 0.5)) / 10:.1f}C '
                          f'gpu_pump={u16le(packet, 22)}rpm')
    print(f'Full reports: outbound={total["outbound"]}, inbound={total["inbound"]}')
    print(f'Invalid CRCs: outbound={bad["outbound"]}, inbound={bad["inbound"]}')
    print(f'Cooling writes: {len(writes)}')
    for timestamp, bus, device, packet in writes:
        prefix_valid = packet[2:11] == COOLING_PREFIX
        print(f'  {timestamp:.6f}s bus={bus} device={device} mode=0x{packet[11]:02x} '
              f'duty=0x{packet[16]:02x} eeprom=0x{packet[3]:02x} known_prefix={prefix_valid}')
        print(f'    {packet.hex()}')
    if telemetry:
        print(f'Valid status reports: {len(telemetry)}; time={telemetry[0][0]:.3f}..{telemetry[-1][0]:.3f}s')
        fans = [u16le(packet, 15) for _, packet in telemetry]
        print(f'Fan RPM range: {min(fans)}..{max(fans)}')
    return 1 if any(bad.values()) else 0


if __name__ == '__main__':
    sys.exit(main())
