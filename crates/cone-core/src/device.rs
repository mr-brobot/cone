use hidapi::{HidApi, HidDevice};
use thiserror::Error;

use crate::{
    controller::Device,
    protocol::{self, FanMode, ProtocolError, Telemetry},
};

const VENDOR_ID: u16 = 0x1b1c;
const PRODUCT_ID: u16 = 0x0c14;
const READ_TIMEOUT_MS: i32 = 1_000;

#[derive(Debug, Error)]
pub enum DeviceError {
    #[error("HID error: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error("expected one Corsair ONE controller, found {0}")]
    DeviceCount(usize),
    #[error("timed out waiting for controller response")]
    Timeout,
    #[error("short HID read: {0} bytes")]
    ShortRead(usize),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
}

pub struct CorsairOne {
    device: HidDevice,
    sequence: u8,
}

impl CorsairOne {
    pub fn open(api: &HidApi) -> Result<Self, DeviceError> {
        let matches: Vec<_> = api
            .device_list()
            .filter(|device| device.vendor_id() == VENDOR_ID && device.product_id() == PRODUCT_ID)
            .collect();
        if matches.len() != 1 {
            return Err(DeviceError::DeviceCount(matches.len()));
        }
        Ok(Self {
            device: matches[0].open_device(api)?,
            sequence: 0,
        })
    }

    fn next_sequence(&mut self) -> u8 {
        self.sequence = self.sequence % 31 + 1;
        self.sequence
    }

    fn exchange(
        &self,
        command: &[u8; protocol::REPORT_LEN],
    ) -> Result<[u8; protocol::REPORT_LEN], DeviceError> {
        let mut output = [0u8; protocol::REPORT_LEN + 1];
        output[1..].copy_from_slice(command);
        let written = self.device.write(&output)?;
        if written != output.len() {
            return Err(DeviceError::ShortRead(written));
        }
        let mut response = [0u8; protocol::REPORT_LEN];
        let read = self.device.read_timeout(&mut response, READ_TIMEOUT_MS)?;
        if read == 0 {
            return Err(DeviceError::Timeout);
        }
        if read != protocol::REPORT_LEN {
            return Err(DeviceError::ShortRead(read));
        }
        Ok(response)
    }
}

impl Device for CorsairOne {
    fn telemetry(&mut self) -> Result<Telemetry, DeviceError> {
        let command = protocol::status_command(self.next_sequence());
        let response = self.exchange(&command)?;
        Ok(protocol::decode_telemetry(&response)?)
    }

    fn set_duty(&mut self, mode: FanMode, duty: u8) -> Result<(), DeviceError> {
        let command = protocol::duty_command(self.next_sequence(), mode, duty)?;
        let response = self.exchange(&command)?;
        protocol::validate_response(&response, 0x10)?;
        Ok(())
    }
}
