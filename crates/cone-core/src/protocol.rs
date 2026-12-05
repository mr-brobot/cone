use thiserror::Error;

pub const REPORT_LEN: usize = 64;
const FEATURE_COOLING: u8 = 0;
const CMD_GET_STATUS: u8 = 0xff;
const CMD_SET_COOLING: u8 = 0x14;
const FAN_MODE_OFFSET: usize = 11;
const FAN_DUTY_OFFSET: usize = 16;
const PUMP_MODE_OFFSET: usize = 23;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FanMode {
    Fixed,
    Watchdog,
}

impl FanMode {
    fn command_byte(self) -> u8 {
        match self {
            Self::Fixed => 0x02,
            Self::Watchdog => 0x03,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("expected 64-byte response, got {0}")]
    InvalidLength(usize),
    #[error("response CRC mismatch")]
    InvalidCrc,
    #[error("unexpected response command 0x{0:02x}")]
    UnexpectedCommand(u8),
    #[error("fan duty must be between 1 and 100 percent")]
    InvalidDuty,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Telemetry {
    pub cpu_coolant_c: f64,
    pub gpu_coolant_c: f64,
    pub fan_rpm: u16,
    pub cpu_pump_rpm: u16,
    pub gpu_pump_rpm: u16,
}

impl Telemetry {
    pub fn control_temperature_c(self) -> f64 {
        self.cpu_coolant_c.max(self.gpu_coolant_c)
    }
}

pub fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0, |mut crc, byte| {
        crc ^= byte;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
        crc
    })
}

pub fn validate_response(response: &[u8], expected_command: u8) -> Result<(), ProtocolError> {
    if response.len() != REPORT_LEN {
        return Err(ProtocolError::InvalidLength(response.len()));
    }
    if crc8(&response[1..]) != 0 {
        return Err(ProtocolError::InvalidCrc);
    }
    if response[2] != expected_command {
        return Err(ProtocolError::UnexpectedCommand(response[2]));
    }
    Ok(())
}

pub fn status_command(sequence: u8) -> [u8; REPORT_LEN] {
    command(sequence, CMD_GET_STATUS, None)
}

pub fn duty_command(
    sequence: u8,
    mode: FanMode,
    duty_percent: u8,
) -> Result<[u8; REPORT_LEN], ProtocolError> {
    if !(1..=100).contains(&duty_percent) {
        return Err(ProtocolError::InvalidDuty);
    }
    let mut data = [0xff; 60];
    data[0] = 0x00;
    data[1] = 0xff;
    data[2] = 0x05;
    data[3..8].fill(0xff);
    data[8] = mode.command_byte();
    data[13] = ((duty_percent as u16 * 255 + 50) / 100) as u8;
    data[20] = 0xff;
    data[27] = 0xff;
    let packet = command(sequence, CMD_SET_COOLING, Some(&data));
    assert_eq!(packet[FAN_MODE_OFFSET], mode.command_byte());
    assert_eq!(packet[FAN_DUTY_OFFSET], data[13]);
    assert_eq!(packet[PUMP_MODE_OFFSET], 0xff);
    Ok(packet)
}

fn command(sequence: u8, cmd: u8, data: Option<&[u8]>) -> [u8; REPORT_LEN] {
    let mut packet = [0u8; REPORT_LEN];
    packet[0] = 0x3f;
    packet[1] = (sequence & 0x1f) << 3 | FEATURE_COOLING;
    packet[2] = cmd;
    if let Some(data) = data {
        packet[3..3 + data.len()].copy_from_slice(data);
    }
    packet[REPORT_LEN - 1] = crc8(&packet[1..REPORT_LEN - 1]);
    packet
}

pub fn decode_telemetry(response: &[u8]) -> Result<Telemetry, ProtocolError> {
    validate_response(response, 0x10)?;
    let gpu_raw = u16le(response, 49) as f64;
    Ok(Telemetry {
        cpu_coolant_c: response[8] as f64 + response[7] as f64 / 255.0,
        gpu_coolant_c: (gpu_raw / 25.6 + 0.5).floor() / 10.0,
        fan_rpm: u16le(response, 15),
        cpu_pump_rpm: u16le(response, 29),
        gpu_pump_rpm: u16le(response, 22),
    })
}

fn u16le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(input: &str) -> Vec<u8> {
        (0..input.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&input[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn builds_captured_fixed_duty_packet() {
        let packet = duty_command(4, FanMode::Fixed, 100).unwrap();
        assert_eq!(
            packet.to_vec(),
            hex(
                "3f201400ff05ffffffffff02ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff1d"
            )
        );
    }

    #[test]
    fn watchdog_packet_differs_from_fixed_only_in_mode_byte() {
        let fixed = duty_command(26, FanMode::Fixed, 50).unwrap();
        let watchdog = duty_command(26, FanMode::Watchdog, 50).unwrap();
        assert_eq!(fixed[FAN_MODE_OFFSET], 0x02);
        assert_eq!(watchdog[FAN_MODE_OFFSET], 0x03);
        assert_eq!(fixed[FAN_DUTY_OFFSET], 0x80);
        assert_eq!(fixed[PUMP_MODE_OFFSET], 0xff);
        assert_eq!(watchdog[PUMP_MODE_OFFSET], 0xff);
        assert_eq!(fixed[3], 0x00);
        assert_eq!(crc8(&fixed[1..]), 0);

        for (offset, (fixed, watchdog)) in fixed.iter().zip(watchdog).enumerate() {
            if offset != FAN_MODE_OFFSET && offset != REPORT_LEN - 1 {
                assert_eq!(fixed, &watchdog, "packet byte {offset}");
            }
        }
        assert_eq!(crc8(&watchdog[1..]), 0);
    }

    #[test]
    fn rejects_invalid_duties_and_responses() {
        assert_eq!(
            duty_command(1, FanMode::Fixed, 0),
            Err(ProtocolError::InvalidDuty)
        );
        assert_eq!(
            decode_telemetry(&[0; 64]),
            Err(ProtocolError::UnexpectedCommand(0))
        );
        let mut response = [0; 64];
        response[2] = 0x10;
        assert_eq!(decode_telemetry(&response), Err(ProtocolError::InvalidCrc));
    }

    #[test]
    fn decodes_captured_response() {
        let response = hex(
            "ffc81007006f23681e1402ffe803ffba070800e80300b10700760000762907000000000000000000000000000000000000031e000000000000000000000000f6",
        );
        let telemetry = decode_telemetry(&response).unwrap();
        assert!((telemetry.cpu_coolant_c - 30.407843).abs() < 0.000001);
        assert_eq!(telemetry.fan_rpm, 1978);
        assert_eq!(telemetry.cpu_pump_rpm, 1833);
        assert_eq!(telemetry.gpu_pump_rpm, 1969);
        assert!((telemetry.gpu_coolant_c - 30.0).abs() < f64::EPSILON);
    }
}
