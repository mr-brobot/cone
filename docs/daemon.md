# Daemon

The daemon starts in **apply** mode. The built-in curve uses the warmer of CPU
and GPU coolant: 40% through 35 °C, interpolating to 55% at 45 °C, 80% at 55 °C,
and 100% at 60 °C. It starts at 40% and adds 2 °C of downward hysteresis.
Every healthy apply-mode iteration sends a hardware watchdog command, even if
the duty is unchanged. The polling interval defaults to two seconds and must be
between one and five seconds. From the third consecutive telemetry failure
onward, the daemon attempts watchdog 100% on every iteration.

On SIGTERM or SIGINT, the daemon stops accepting mode changes, closes telemetry
streams, and makes one bounded best-effort attempt to restore fixed 40%.
`TimeoutStopSec=30` covers the two independent ten-second shutdown waits. Only
stop the daemon in a safe thermal situation. A crash, hang, forced kill, or USB
failure can prevent cleanup; watchdog refreshes then stop and the fan can coast
to zero. Corsair's separate hardware overheat response is the backstop.

Pumps, lighting, and EEPROM are never modified. Reboot/reset clears
nonpersistent writes. Cancelling `cone telemetry --watch` does not stop or change
the daemon. Streaming uses bounded buffering; a sequence gap indicates missed
observations.
