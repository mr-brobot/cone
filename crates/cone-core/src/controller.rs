use crate::{
    curve,
    device::DeviceError,
    protocol::{FanMode, Telemetry},
};

pub const INITIAL_DUTY: u8 = 40;
pub const SHUTDOWN_DUTY: u8 = 40;
const HYSTERESIS_C: f64 = 2.0;
const MAX_CONSECUTIVE_ERRORS: u64 = 3;

pub trait Device {
    fn telemetry(&mut self) -> Result<Telemetry, DeviceError>;
    fn set_duty(&mut self, mode: FanMode, duty: u8) -> Result<(), DeviceError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlPolicy {
    Continuous,
    Once,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppliedDuty {
    pub mode: FanMode,
    pub duty: u8,
}

#[derive(Debug)]
pub struct Observation {
    pub telemetry: Option<Telemetry>,
    pub telemetry_error: Option<DeviceError>,
    pub proposed_duty: u8,
    pub applied_duty: Option<AppliedDuty>,
    pub write_error: Option<DeviceError>,
    pub consecutive_telemetry_errors: u64,
    pub continuous: bool,
    pub apply: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ControlState {
    duty: u8,
}

impl ControlState {
    pub fn new() -> Self {
        Self { duty: INITIAL_DUTY }
    }

    pub fn update(&mut self, temperature_c: f64) -> u8 {
        let upper = curve::duty_for_temperature(temperature_c);
        let lower = curve::duty_for_temperature(temperature_c - HYSTERESIS_C);
        self.duty = self.duty.clamp(lower, upper);
        self.duty
    }
}

impl Default for ControlState {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Controller {
    control: ControlState,
    policy: ControlPolicy,
    consecutive_telemetry_errors: u64,
    last_applied: Option<AppliedDuty>,
}

impl Controller {
    pub fn new(policy: ControlPolicy) -> Self {
        Self {
            control: ControlState::new(),
            policy,
            consecutive_telemetry_errors: 0,
            last_applied: None,
        }
    }

    pub fn poll<D: Device>(
        &mut self,
        device: &mut D,
        apply: bool,
    ) -> Result<Observation, DeviceError> {
        let mut observation = Observation {
            telemetry: None,
            telemetry_error: None,
            proposed_duty: self.control.duty,
            applied_duty: self.last_applied,
            write_error: None,
            consecutive_telemetry_errors: self.consecutive_telemetry_errors,
            continuous: self.policy == ControlPolicy::Continuous,
            apply,
        };

        match device.telemetry() {
            Ok(telemetry) => {
                self.consecutive_telemetry_errors = 0;
                observation.consecutive_telemetry_errors = 0;
                observation.proposed_duty = match self.policy {
                    ControlPolicy::Continuous => {
                        self.control.update(telemetry.control_temperature_c())
                    }
                    ControlPolicy::Once => {
                        curve::duty_for_temperature(telemetry.control_temperature_c())
                    }
                };
                observation.telemetry = Some(telemetry);
                if apply {
                    let mode = match self.policy {
                        ControlPolicy::Continuous => FanMode::Watchdog,
                        ControlPolicy::Once => FanMode::Fixed,
                    };
                    let duty = observation.proposed_duty;
                    self.write_duty(device, &mut observation, mode, duty)?;
                }
            }
            Err(error) => {
                self.consecutive_telemetry_errors =
                    self.consecutive_telemetry_errors.saturating_add(1);
                observation.consecutive_telemetry_errors = self.consecutive_telemetry_errors;
                observation.telemetry_error = Some(error);
                if apply
                    && self.policy == ControlPolicy::Continuous
                    && self.consecutive_telemetry_errors >= MAX_CONSECUTIVE_ERRORS
                {
                    self.write_duty(device, &mut observation, FanMode::Watchdog, 100)?;
                }
            }
        }
        Ok(observation)
    }

    pub fn shutdown<D: Device>(&mut self, device: &mut D) -> Result<(), DeviceError> {
        device.set_duty(FanMode::Fixed, SHUTDOWN_DUTY)?;
        self.last_applied = Some(AppliedDuty {
            mode: FanMode::Fixed,
            duty: SHUTDOWN_DUTY,
        });
        Ok(())
    }

    fn write_duty<D: Device>(
        &mut self,
        device: &mut D,
        observation: &mut Observation,
        mode: FanMode,
        duty: u8,
    ) -> Result<(), DeviceError> {
        match device.set_duty(mode, duty) {
            Ok(()) => {
                let applied = AppliedDuty { mode, duty };
                self.last_applied = Some(applied);
                observation.applied_duty = Some(applied);
                Ok(())
            }
            Err(error) => {
                observation.applied_duty = self.last_applied;
                observation.write_error = Some(error);
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::protocol::ProtocolError;
    use rstest::rstest;

    #[derive(Default)]
    struct MockDevice {
        telemetry: VecDeque<Result<Telemetry, DeviceError>>,
        writes: VecDeque<Result<(), DeviceError>>,
        commands: Vec<(FanMode, u8)>,
    }

    impl MockDevice {
        fn healthy(temperature_c: f64) -> Result<Telemetry, DeviceError> {
            Ok(Telemetry {
                cpu_coolant_c: temperature_c,
                gpu_coolant_c: 0.0,
                fan_rpm: 1000,
                cpu_pump_rpm: 2000,
                gpu_pump_rpm: 2000,
            })
        }

        fn failure() -> DeviceError {
            ProtocolError::InvalidCrc.into()
        }
    }

    impl Device for MockDevice {
        fn telemetry(&mut self) -> Result<Telemetry, DeviceError> {
            self.telemetry
                .pop_front()
                .unwrap_or_else(|| Self::healthy(40.0))
        }

        fn set_duty(&mut self, mode: FanMode, duty: u8) -> Result<(), DeviceError> {
            self.commands.push((mode, duty));
            self.writes.pop_front().unwrap_or(Ok(()))
        }
    }

    #[test]
    fn starts_at_idle_duty() {
        assert_eq!(ControlState::new().duty, 40);
    }

    #[rstest]
    #[case(40.0, 45)]
    #[case(60.0, 92)]
    fn increases_immediately(#[case] temperature_c: f64, #[case] expected: u8) {
        let mut control = ControlState::new();
        assert_eq!(control.update(temperature_c), expected);
    }

    #[test]
    fn retains_duty_inside_hysteresis_band() {
        let mut control = ControlState::new();
        control.update(50.0);
        assert_eq!(control.duty, 63);
        assert_eq!(control.update(49.0), 63);
        assert_eq!(control.update(48.5), 63);
    }

    #[test]
    fn decreases_after_clearing_lower_curve() {
        let mut control = ControlState::new();
        control.update(45.0);
        assert_eq!(control.update(42.0), 51);
        assert_eq!(control.update(42.0), 51);
        assert_eq!(control.update(35.0), 40);
    }

    #[rstest]
    #[case(35.0, 40)]
    #[case(40.0, 48)]
    #[case(45.0, 55)]
    #[case(60.0, 100)]
    fn one_shot_uses_raw_curve(#[case] temperature_c: f64, #[case] expected: u8) {
        let mut device = MockDevice {
            telemetry: VecDeque::from([MockDevice::healthy(temperature_c)]),
            ..MockDevice::default()
        };
        let mut controller = Controller::new(ControlPolicy::Once);
        assert_eq!(
            controller.poll(&mut device, false).unwrap().proposed_duty,
            expected
        );
        assert_eq!(controller.control.duty, INITIAL_DUTY);
        assert!(device.commands.is_empty());
    }

    #[test]
    fn refreshes_watchdog_even_when_duty_is_unchanged() {
        let mut device = MockDevice::default();
        let mut controller = Controller::new(ControlPolicy::Continuous);
        for _ in 0..2 {
            controller.poll(&mut device, true).unwrap();
        }
        assert_eq!(
            device.commands,
            vec![(FanMode::Watchdog, 45), (FanMode::Watchdog, 45)]
        );
    }

    #[test]
    fn dry_run_does_not_write() {
        let mut device = MockDevice::default();
        let mut controller = Controller::new(ControlPolicy::Continuous);
        controller.poll(&mut device, false).unwrap();
        assert!(device.commands.is_empty());
    }

    #[test]
    fn failed_writes_do_not_update_last_applied() {
        let mut device = MockDevice::default();
        let mut controller = Controller::new(ControlPolicy::Continuous);
        let first = controller.poll(&mut device, true).unwrap();
        device.writes.push_back(Err(DeviceError::Timeout));
        let observation = controller.poll(&mut device, true).unwrap();
        assert!(matches!(
            observation.write_error,
            Some(DeviceError::Timeout)
        ));
        assert_eq!(controller.last_applied, first.applied_duty);
    }

    #[test]
    fn repeatedly_attempts_fail_safe_from_third_telemetry_failure() {
        let mut device = MockDevice {
            telemetry: (0..4).map(|_| Err(MockDevice::failure())).collect(),
            ..MockDevice::default()
        };
        let mut controller = Controller::new(ControlPolicy::Continuous);
        for expected_errors in 1..=4 {
            let observation = controller.poll(&mut device, true).unwrap();
            assert_eq!(observation.consecutive_telemetry_errors, expected_errors);
        }
        assert_eq!(
            device.commands,
            vec![(FanMode::Watchdog, 100), (FanMode::Watchdog, 100)]
        );
    }

    #[test]
    fn successful_telemetry_resets_failure_count() {
        let mut device = MockDevice {
            telemetry: VecDeque::from([
                Err(MockDevice::failure()),
                Err(MockDevice::failure()),
                MockDevice::healthy(40.0),
            ]),
            ..MockDevice::default()
        };
        let mut controller = Controller::new(ControlPolicy::Continuous);
        controller.poll(&mut device, true).unwrap();
        controller.poll(&mut device, true).unwrap();
        let observation = controller.poll(&mut device, true).unwrap();
        assert_eq!(observation.consecutive_telemetry_errors, 0);
        assert_eq!(device.commands, vec![(FanMode::Watchdog, 45)]);
    }

    #[test]
    fn failed_fail_safe_write_does_not_replace_last_applied() {
        let mut device = MockDevice {
            telemetry: VecDeque::from([
                MockDevice::healthy(40.0),
                Err(MockDevice::failure()),
                Err(MockDevice::failure()),
                Err(MockDevice::failure()),
            ]),
            ..MockDevice::default()
        };
        let mut controller = Controller::new(ControlPolicy::Continuous);
        let first = controller.poll(&mut device, true).unwrap();
        controller.poll(&mut device, true).unwrap();
        controller.poll(&mut device, true).unwrap();
        device.writes.push_back(Err(DeviceError::Timeout));
        let observation = controller.poll(&mut device, true).unwrap();
        assert!(matches!(
            observation.write_error,
            Some(DeviceError::Timeout)
        ));
        assert_eq!(controller.last_applied, first.applied_duty);
    }

    #[test]
    fn one_shot_apply_uses_fixed_duty() {
        let mut device = MockDevice::default();
        let mut controller = Controller::new(ControlPolicy::Once);
        controller.poll(&mut device, true).unwrap();
        assert_eq!(device.commands, vec![(FanMode::Fixed, 48)]);
    }

    #[test]
    fn shutdown_restores_fixed_duty() {
        let mut device = MockDevice::default();
        let mut controller = Controller::new(ControlPolicy::Continuous);
        controller.shutdown(&mut device).unwrap();
        assert_eq!(device.commands, vec![(FanMode::Fixed, SHUTDOWN_DUTY)]);
        assert_eq!(
            controller.last_applied,
            Some(AppliedDuty {
                mode: FanMode::Fixed,
                duty: SHUTDOWN_DUTY,
            })
        );
    }
}
