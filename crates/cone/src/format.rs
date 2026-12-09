use std::{
    fmt::Write as _,
    time::{Duration, SystemTime},
};

use cone_proto::{
    Timestamp,
    v1::{
        ChassisState, ControllerEvent, CpuState, ErrorDetail, GetStatusResponse, GpuState,
        SetModeResponse,
    },
};

use crate::cli::OutputFormat;

pub fn status(status: &GetStatusResponse, format: OutputFormat) -> anyhow::Result<String> {
    match format {
        OutputFormat::Text => Ok(status_text(status, SystemTime::now())),
        OutputFormat::Json => json(status),
    }
}

pub fn mode(mode: &SetModeResponse, format: OutputFormat) -> anyhow::Result<String> {
    match format {
        OutputFormat::Text => Ok(mode_text(mode)),
        OutputFormat::Json => json(mode),
    }
}

pub fn event(event: &ControllerEvent, format: OutputFormat) -> anyhow::Result<String> {
    match format {
        OutputFormat::Text => Ok(event_text(event)),
        OutputFormat::Json => json(event),
    }
}

fn json(value: &impl serde::Serialize) -> anyhow::Result<String> {
    Ok(serde_json::to_string(value)?)
}

fn status_text(status: &GetStatusResponse, now: SystemTime) -> String {
    let mut output = String::new();
    writeln!(output, "controller: {:?}", status.controller()).unwrap();
    writeln!(output, "mode: {:?}", status.mode()).unwrap();
    writeln!(output, "device: {:?}", status.device()).unwrap();
    write_duty(&mut output, status.duty);
    if let Some(error) = &status.error {
        write_error(&mut output, error);
    }
    if let Some(chassis) = &status.chassis {
        write_chassis(&mut output, chassis);
    }
    if let Some(cpu) = &status.cpu {
        write_cpu(&mut output, cpu);
    }
    if let Some(gpu) = &status.gpu {
        write_gpu(&mut output, gpu);
    }

    write!(output, "uptime: ").unwrap();
    match uptime(status.started.as_ref(), now) {
        Some(uptime) => write!(output, "{:.1}s", uptime.as_secs_f64()).unwrap(),
        None => output.push_str("unknown"),
    }
    output
}

fn mode_text(mode: &SetModeResponse) -> String {
    let mut output = format!("mode: {:?}\n", mode.mode());
    if let Some(duty) = mode.duty {
        writeln!(output, "hardware: {:?} {}%", mode.mode(), duty).unwrap();
    }
    output.pop();
    output
}

fn event_text(event: &ControllerEvent) -> String {
    let mut output = String::new();
    write_duty(&mut output, event.duty);
    if let Some(chassis) = &event.chassis {
        write_chassis(&mut output, chassis);
    }
    if let Some(cpu) = &event.cpu {
        write_cpu(&mut output, cpu);
    }
    if let Some(gpu) = &event.gpu {
        write_gpu(&mut output, gpu);
    }
    if let Some(error) = &event.error {
        write_error(&mut output, error);
    }
    output.pop();
    output
}

fn write_duty(output: &mut String, duty: Option<u32>) {
    if let Some(duty) = duty {
        writeln!(output, "applied duty: {duty}%").unwrap();
    }
}

fn write_chassis(output: &mut String, chassis: &ChassisState) {
    writeln!(output, "chassis fan: {} RPM", chassis.fan).unwrap();
}

fn write_cpu(output: &mut String, cpu: &CpuState) {
    writeln!(output, "cpu coolant: {:.2} C", cpu.coolant).unwrap();
    writeln!(output, "cpu pump: {} RPM", cpu.pump).unwrap();
}

fn write_gpu(output: &mut String, gpu: &GpuState) {
    writeln!(output, "gpu coolant: {:.2} C", gpu.coolant).unwrap();
    writeln!(output, "gpu pump: {} RPM", gpu.pump).unwrap();
}

fn write_error(output: &mut String, error: &ErrorDetail) {
    writeln!(output, "error: {}: {}", error.kind, error.message).unwrap();
}

fn uptime(started: Option<&Timestamp>, now: SystemTime) -> Option<Duration> {
    let started = started?;
    let seconds = u64::try_from(started.seconds).ok()?;
    let nanos = u32::try_from(started.nanos).ok()?;
    if nanos >= 1_000_000_000 {
        return None;
    }

    let timestamp = Duration::from_secs(seconds).checked_add(Duration::from_nanos(nanos.into()))?;
    let now = now.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    Some(now.saturating_sub(timestamp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cone_proto::v1::{ControllerState, DeviceState, FanMode};

    #[test]
    fn status_uses_unknown_for_invalid_timestamp() {
        let status = GetStatusResponse {
            started: Some(Timestamp {
                seconds: 0,
                nanos: 1_000_000_000,
            }),
            ..Default::default()
        };

        let output = status_text(&status, SystemTime::UNIX_EPOCH + Duration::from_secs(1));

        assert!(output.ends_with("uptime: unknown"));
    }

    #[test]
    fn status_calculates_uptime_at_supplied_time() {
        let status = GetStatusResponse {
            started: Some(Timestamp {
                seconds: 1,
                nanos: 200_000_000,
            }),
            ..Default::default()
        };

        let output = status_text(
            &status,
            SystemTime::UNIX_EPOCH + Duration::from_millis(3_500),
        );

        assert!(output.ends_with("uptime: 2.3s"));
    }

    #[test]
    fn empty_event_has_empty_text_representation() {
        assert_eq!(event_text(&ControllerEvent::default()), "");
    }

    fn complete_status() -> GetStatusResponse {
        GetStatusResponse {
            controller: ControllerState::Ready.into(),
            mode: FanMode::Adaptive.into(),
            device: DeviceState::Connected.into(),
            started: Some(Timestamp {
                seconds: 1,
                nanos: 200_000_000,
            }),
            cpu: Some(CpuState {
                coolant: 40.25,
                pump: 2_000,
            }),
            gpu: Some(GpuState {
                coolant: 35.5,
                pump: 2_100,
            }),
            chassis: Some(ChassisState { fan: 1_000 }),
            duty: Some(40),
            error: Some(ErrorDetail {
                kind: "device".into(),
                message: "recovered".into(),
                at: Some(Timestamp {
                    seconds: 2,
                    nanos: 0,
                }),
            }),
        }
    }

    #[test]
    fn snapshots_complete_status_output() {
        let response = complete_status();
        insta::assert_snapshot!(
            "status_json_complete",
            status(&response, OutputFormat::Json).unwrap()
        );
        insta::assert_snapshot!(
            "status_text_complete",
            status_text(
                &response,
                SystemTime::UNIX_EPOCH + Duration::from_millis(3_500),
            )
        );
    }

    #[test]
    fn snapshots_minimal_status_output() {
        insta::assert_snapshot!(
            "status_json_minimal",
            status(&GetStatusResponse::default(), OutputFormat::Json).unwrap()
        );
        insta::assert_snapshot!(
            "status_text_minimal",
            status_text(&GetStatusResponse::default(), SystemTime::UNIX_EPOCH)
        );
    }

    #[test]
    fn snapshots_mode_output() {
        let response = SetModeResponse {
            mode: FanMode::Fixed.into(),
            duty: Some(40),
        };
        insta::assert_snapshot!(
            "mode_json_fixed",
            mode(&response, OutputFormat::Json).unwrap()
        );
        insta::assert_snapshot!("mode_text_fixed", mode_text(&response));
        insta::assert_snapshot!(
            "mode_text_without_duty",
            mode_text(&SetModeResponse {
                mode: FanMode::Adaptive.into(),
                duty: None,
            })
        );
    }

    #[test]
    fn snapshots_populated_event_output() {
        let status = complete_status();
        let response = ControllerEvent {
            sequence: 7,
            controller: status.controller,
            mode: status.mode,
            device: status.device,
            observed: Some(Timestamp {
                seconds: 3,
                nanos: 500_000_000,
            }),
            cpu: status.cpu,
            gpu: status.gpu,
            chassis: status.chassis,
            duty: status.duty,
            error: status.error,
        };
        insta::assert_snapshot!(
            "event_json_complete",
            event(&response, OutputFormat::Json).unwrap()
        );
        insta::assert_snapshot!("event_text_complete", event_text(&response));
    }
}
