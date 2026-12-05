# Cooling

## Verified Findings

- Fixed-duty fan mode `0x02` sustains fan speed. Watchdog mode `0x03` requires periodic refreshes; fan returns to 0 RPM after ~16 seconds without a refresh.
- CPU and GPU coolant temperatures, both pump speeds, and fan RPM are readable from Linux.
- Nonpersistent commands reset after reboot. EEPROM writes have not been tested.

## Chassis Fan

The Corsair ONE Pro receives chassis fan commands as a 64-byte HID feature report.
These commands set the chassis fan speed and are composed of the following values:

- `mode` - one byte; `0x02` for fixed, `0x03` for watchdog
- `speed` - two bytes; encoding and use are unverfied
- `temperature` - two bytes; encoding and use are unverified
- `duty` - single byte; value between `0x00` and `0xff`

_Note: These are unofficial names used in this project.
No official protocol documentation is publicly available.
These values were discovered in [OpenLinkHub](https://github.com/jurkovic-nikola/OpenLinkHub/blob/48053d6330a364cf4425e8eb4c0de97ae34d87a4/src/devices/cone/cone.go#L2303-L2308),
[`FanControl.CorsairLink`](https://github.com/EvanMulawski/FanControl.CorsairLink/blob/4bf8cbb5bed2a354fd53ddebc2c86058c1d1c2b6/src/devices/hydro_platinum/HydroPlatinumDataWriter.cs#L79),
and [`liquidctl`](https://github.com/liquidctl/liquidctl/blob/292dc561361cfbc0cdee155c26662131fe160989/liquidctl/driver/hydro_platinum.py#L63) protocol implementations._

TODO: show example HID report.

[Corsair support documentation](https://help.corsair.com/hc/en-us/articles/360025312012-CORSAIR-ONE-LED-Error-Conditions-Auto-Detection-of-Pump-Failure-or-Overheating)
indicates the use of watchdog timer mechanisms for hardware monitoring.
USB captures show that iCUE writes fan commands in watchdog mode.
In watchdog mode, duty remains constant for ~16 seconds and requires periodic refresh to sustain duty.

```log
07:53:38 REPEATING_MODE03 cpu=28.91C gpu=28.3C fan=1981rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:40 REPEATING_MODE03 cpu=28.75C gpu=28.2C fan=1981rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:41 STOPPED_MODE03 cpu=28.70C gpu=28.2C fan=1981rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:43 STOPPED_MODE03 cpu=28.62C gpu=28.1C fan=1981rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:45 STOPPED_MODE03 cpu=28.59C gpu=28.1C fan=1981rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:47 STOPPED_MODE03 cpu=28.56C gpu=28.0C fan=1980rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:49 STOPPED_MODE03 cpu=28.56C gpu=28.0C fan=1980rpm cpu_pump=1833rpm gpu_pump=1965rpm
07:53:52 STOPPED_MODE03 cpu=28.56C gpu=28.0C fan=1980rpm cpu_pump=1833rpm gpu_pump=1967rpm
07:53:54 STOPPED_MODE03 cpu=28.56C gpu=27.9C fan=1980rpm cpu_pump=1831rpm gpu_pump=1967rpm
07:53:56 STOPPED_MODE03 cpu=28.56C gpu=27.9C fan=1980rpm cpu_pump=1831rpm gpu_pump=1967rpm
07:53:58 STOPPED_MODE03 cpu=28.38C gpu=27.8C fan=1972rpm cpu_pump=1831rpm gpu_pump=1967rpm
07:54:00 STOPPED_MODE03 cpu=28.28C gpu=27.8C fan=948rpm cpu_pump=1835rpm gpu_pump=1973rpm
07:54:02 STOPPED_MODE03 cpu=28.22C gpu=27.7C fan=565rpm cpu_pump=1837rpm gpu_pump=1973rpm
07:54:04 STOPPED_MODE03 cpu=28.19C gpu=27.7C fan=330rpm cpu_pump=1842rpm gpu_pump=1975rpm
07:54:06 STOPPED_MODE03 cpu=28.16C gpu=27.7C fan=185rpm cpu_pump=1842rpm gpu_pump=1976rpm
07:54:08 STOPPED_MODE03 cpu=28.13C gpu=27.6C fan=4rpm cpu_pump=1844rpm gpu_pump=1976rpm
07:54:10 STOPPED_MODE03 cpu=28.13C gpu=27.6C fan=0rpm cpu_pump=1844rpm gpu_pump=1977rpm
```

One interpretation of this data is that a 16-second timer is reset when the USB controller receives a `0x03` (watchdog) command.
The timer sustains power to the fan, which falls to 0 RPM ~15 seconds after the timer.
This capture used watchdog commands at 100% duty; low-duty watchdog behavior is unverified.

Responses are delivered through an interrupt-IN endpoint as 64-byte HID input reports.
