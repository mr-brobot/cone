use std::time::SystemTime;

use cone_core::protocol::{FanMode as HardwareFanMode, Telemetry};
use cone_proto::{
    timestamp,
    v1::{
        ChassisState, ControllerEvent, ControllerState, CpuState, DeviceState, ErrorDetail,
        FanMode, GetStatusResponse, GpuState,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppliedDuty {
    pub mode: HardwareFanMode,
    pub duty: u8,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub started_at: SystemTime,
    pub state: ControllerState,
    pub device_state: DeviceState,
    pub mode: FanMode,
    pub telemetry: Option<Telemetry>,
    pub observed_at: Option<SystemTime>,
    pub last_applied: Option<AppliedDuty>,
    pub last_error: Option<ErrorDetail>,
    pub sequence: u64,
}

impl Snapshot {
    pub fn new(started_at: SystemTime) -> Self {
        Self {
            started_at,
            state: ControllerState::Starting,
            device_state: DeviceState::Unspecified,
            mode: FanMode::Adaptive,
            telemetry: None,
            observed_at: None,
            last_applied: None,
            last_error: None,
            sequence: 0,
        }
    }

    pub fn status(&self) -> GetStatusResponse {
        let (cpu, gpu, chassis) = self.components();
        GetStatusResponse {
            controller: self.state.into(),
            mode: self.mode.into(),
            device: self.device_state.into(),
            started: Some(timestamp(self.started_at)),
            cpu,
            gpu,
            chassis,
            duty: self.last_applied.map(|applied| u32::from(applied.duty)),
            error: self.last_error.clone(),
        }
    }

    pub fn event(&self) -> Option<ControllerEvent> {
        let (cpu, gpu, chassis) = self.components();
        Some(ControllerEvent {
            sequence: self.sequence,
            controller: self.state.into(),
            mode: self.mode.into(),
            device: self.device_state.into(),
            observed: Some(timestamp(self.observed_at?)),
            cpu,
            gpu,
            chassis,
            duty: self.last_applied.map(|applied| u32::from(applied.duty)),
            error: self.last_error.clone(),
        })
    }

    fn components(&self) -> (Option<CpuState>, Option<GpuState>, Option<ChassisState>) {
        self.telemetry.map_or((None, None, None), |telemetry| {
            (
                Some(CpuState {
                    coolant: telemetry.cpu_coolant_c,
                    pump: u32::from(telemetry.cpu_pump_rpm),
                }),
                Some(GpuState {
                    coolant: telemetry.gpu_coolant_c,
                    pump: u32::from(telemetry.gpu_pump_rpm),
                }),
                Some(ChassisState {
                    fan: u32::from(telemetry.fan_rpm),
                }),
            )
        })
    }
}

pub fn error(kind: &str, message: impl Into<String>) -> ErrorDetail {
    ErrorDetail {
        kind: kind.into(),
        message: message.into(),
        at: Some(timestamp(SystemTime::now())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_component_state_and_last_applied_duty() {
        let mut snapshot = Snapshot::new(SystemTime::UNIX_EPOCH);
        snapshot.observed_at = Some(SystemTime::UNIX_EPOCH);
        snapshot.sequence = 7;
        snapshot.device_state = DeviceState::Disconnected;
        snapshot.telemetry = Some(Telemetry {
            cpu_coolant_c: 40.0,
            gpu_coolant_c: 30.0,
            fan_rpm: 1000,
            cpu_pump_rpm: 2000,
            gpu_pump_rpm: 2100,
        });
        snapshot.last_applied = Some(AppliedDuty {
            mode: HardwareFanMode::Watchdog,
            duty: 45,
        });
        let status = snapshot.status();
        assert_eq!(status.cpu.unwrap().coolant, 40.0);
        assert_eq!(status.gpu.unwrap().pump, 2100);
        assert_eq!(status.chassis.unwrap().fan, 1000);
        assert_eq!(status.duty, Some(45));
        assert_eq!(status.device(), DeviceState::Disconnected);
        let event = snapshot.event().unwrap();
        assert_eq!(event.sequence, 7);
        assert_eq!(event.observed.unwrap().seconds, 0);
    }

    #[test]
    fn no_event_before_first_observation() {
        assert!(Snapshot::new(SystemTime::now()).event().is_none());
    }
}
