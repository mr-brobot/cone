use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, SystemTime},
};

use cone_core::{
    controller::{ControlPolicy, Controller, Device},
    protocol::FanMode as HardwareFanMode,
};
use cone_proto::v1::{ControllerState, DeviceState, FanMode};
use tokio::sync::{broadcast, oneshot, watch};

use crate::state::{self, AppliedDuty, Snapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerError {
    Unavailable,
    WriteFailed,
}

#[derive(Debug)]
pub enum Command {
    SetMode(FanMode, oneshot::Sender<Result<Snapshot, WorkerError>>),
    Shutdown(oneshot::Sender<Result<Snapshot, WorkerError>>),
}

#[derive(Clone)]
pub struct WorkerHandle {
    commands: Sender<Command>,
    snapshots: watch::Receiver<Snapshot>,
    events: broadcast::Sender<Snapshot>,
    stopping: Arc<AtomicBool>,
}

impl WorkerHandle {
    pub fn snapshot(&self) -> Snapshot {
        self.snapshots.borrow().clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Snapshot> {
        self.events.subscribe()
    }

    pub fn snapshots(&self) -> watch::Receiver<Snapshot> {
        self.snapshots.clone()
    }

    pub async fn set_mode(&self, mode: FanMode) -> Result<Snapshot, WorkerError> {
        if self.stopping.load(Ordering::Acquire) {
            return Err(WorkerError::Unavailable);
        }
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Command::SetMode(mode, reply))
            .map_err(|_| WorkerError::Unavailable)?;
        response.await.map_err(|_| WorkerError::Unavailable)?
    }

    pub async fn shutdown(&mut self) -> Result<Snapshot, WorkerError> {
        self.stopping.store(true, Ordering::Release);
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Command::Shutdown(reply))
            .map_err(|_| WorkerError::Unavailable)?;
        response.await.map_err(|_| WorkerError::Unavailable)?
    }
}

pub struct Publisher {
    snapshots: watch::Sender<Snapshot>,
    events: broadcast::Sender<Snapshot>,
    stopping: Arc<AtomicBool>,
    current: Snapshot,
}

impl Publisher {
    pub fn new(started_at: SystemTime) -> (Self, watch::Receiver<Snapshot>) {
        let (snapshots, receiver) = watch::channel(Snapshot::new(started_at));
        let (events, _) = broadcast::channel(64);
        (
            Self {
                snapshots,
                events,
                stopping: Arc::new(AtomicBool::new(false)),
                current: Snapshot::new(started_at),
            },
            receiver,
        )
    }

    pub fn handle(&self, commands: Sender<Command>) -> WorkerHandle {
        WorkerHandle {
            commands,
            snapshots: self.snapshots.subscribe(),
            events: self.events.clone(),
            stopping: self.stopping.clone(),
        }
    }

    pub fn update(&mut self, snapshot: Snapshot) {
        self.current = snapshot;
        self.snapshots.send_replace(self.current.clone());
    }

    pub fn publish_observation(&mut self, snapshot: Snapshot) {
        self.update(snapshot);
        let _ = self.events.send(self.current.clone());
    }

    pub fn current(&self) -> Snapshot {
        self.current.clone()
    }
}

pub fn spawn_real(
    interval: Duration,
    mut publisher: Publisher,
) -> std::io::Result<(WorkerHandle, thread::JoinHandle<()>)> {
    let (commands, receiver) = mpsc::channel();
    let handle = publisher.handle(commands.clone());
    let thread = thread::Builder::new()
        .name("cone-hid".into())
        .spawn(move || {
            let api = match hidapi::HidApi::new() {
                Ok(api) => api,
                Err(error) => {
                    tracing::error!(%error, "failed to initialize HID API");
                    let mut snapshot = publisher.current();
                    snapshot.state = ControllerState::Failed;
                    snapshot.device_state = DeviceState::Failed;
                    snapshot.last_error = Some(state::error("device", error.to_string()));
                    publisher.update(snapshot);
                    return;
                }
            };
            let device = match cone_core::device::CorsairOne::open(&api) {
                Ok(device) => device,
                Err(error) => {
                    tracing::error!(%error, "failed to open cooling controller");
                    let mut snapshot = publisher.current();
                    snapshot.state = ControllerState::Failed;
                    snapshot.device_state = DeviceState::Failed;
                    snapshot.last_error = Some(state::error("device", error.to_string()));
                    publisher.update(snapshot);
                    return;
                }
            };
            tracing::info!("opened cooling controller; starting adaptive mode");
            run(device, interval, receiver, publisher);
        })?;
    Ok((handle, thread))
}

pub fn run<D: Device>(
    mut device: D,
    interval: Duration,
    commands: Receiver<Command>,
    mut publisher: Publisher,
) {
    let mut controller = Controller::new(ControlPolicy::Continuous);
    let mut mode = FanMode::Adaptive;
    loop {
        let observation = controller
            .poll(&mut device, mode == FanMode::Adaptive)
            .expect("controller preserves failed writes in observations");
        let mut snapshot = publisher.current();
        snapshot.sequence = snapshot.sequence.saturating_add(1);
        snapshot.observed_at = Some(SystemTime::now());
        snapshot.mode = mode;
        snapshot.last_applied = observation.applied_duty.map(|applied| AppliedDuty {
            mode: applied.mode,
            duty: applied.duty,
        });
        snapshot.telemetry = observation.telemetry;
        let previous = publisher.current();
        snapshot.last_error = observation
            .write_error
            .or(observation.telemetry_error)
            .map(|error| state::error("device", error.to_string()));
        if snapshot.last_error != previous.last_error {
            match &snapshot.last_error {
                Some(error) => {
                    tracing::error!(kind = %error.kind, message = %error.message, "controller observation failed")
                }
                None => tracing::info!("controller observation recovered"),
            }
        }
        if snapshot.last_applied != previous.last_applied
            && let Some(applied) = snapshot.last_applied
        {
            tracing::info!(mode = ?applied.mode, duty = applied.duty, "applied cooling duty");
        }
        snapshot.device_state = if observation.telemetry.is_none() {
            DeviceState::Disconnected
        } else {
            DeviceState::Connected
        };
        snapshot.state = if snapshot.last_error.is_some() {
            ControllerState::Degraded
        } else {
            ControllerState::Ready
        };
        publisher.publish_observation(snapshot);

        match commands.recv_timeout(interval) {
            Ok(Command::SetMode(new_mode, reply)) => {
                let snapshot = change_mode(&mut device, &mut publisher, &mut mode, new_mode);
                let result = if new_mode == FanMode::Fixed && snapshot.last_error.is_some() {
                    Err(WorkerError::WriteFailed)
                } else {
                    Ok(snapshot)
                };
                let _ = reply.send(result);
            }
            Ok(Command::Shutdown(reply)) => {
                let result = shutdown(&mut device, &mut controller, &mut publisher);
                let _ = reply.send(result);
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

fn change_mode<D: Device>(
    device: &mut D,
    publisher: &mut Publisher,
    current: &mut FanMode,
    requested: FanMode,
) -> Snapshot {
    let mut snapshot = publisher.current();
    snapshot.last_error = None;
    if requested == FanMode::Fixed && *current != FanMode::Fixed {
        if let Err(error) = device.set_duty(HardwareFanMode::Fixed, 40) {
            tracing::error!(%error, "fixed-mode transition write failed");
            snapshot.last_error = Some(state::error("device", error.to_string()));
            snapshot.state = ControllerState::Degraded;
            publisher.update(snapshot.clone());
            return snapshot;
        }
        snapshot.last_applied = Some(AppliedDuty {
            mode: HardwareFanMode::Fixed,
            duty: 40,
        });
    }
    *current = requested;
    snapshot.mode = requested;
    publisher.update(snapshot.clone());
    snapshot
}

fn shutdown<D: Device>(
    device: &mut D,
    controller: &mut Controller,
    publisher: &mut Publisher,
) -> Result<Snapshot, WorkerError> {
    let mut snapshot = publisher.current();
    snapshot.state = ControllerState::Stopping;
    let result = controller.shutdown(device).map_err(|error| {
        tracing::error!(%error, "shutdown fail-safe write failed");
        snapshot.last_error = Some(state::error("device", error.to_string()));
        WorkerError::WriteFailed
    });
    if result.is_ok() {
        snapshot.last_applied = Some(AppliedDuty {
            mode: HardwareFanMode::Fixed,
            duty: 40,
        });
        snapshot.last_error = None;
    }
    publisher.update(snapshot.clone());
    result.map(|()| snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cone_core::device::DeviceError;

    #[derive(Clone)]
    struct MockDevice {
        fail_writes: bool,
        commands: std::sync::Arc<std::sync::Mutex<Vec<(HardwareFanMode, u8)>>>,
    }

    impl Device for MockDevice {
        fn telemetry(&mut self) -> Result<cone_core::protocol::Telemetry, DeviceError> {
            Ok(cone_core::protocol::Telemetry {
                cpu_coolant_c: 40.0,
                gpu_coolant_c: 30.0,
                fan_rpm: 1000,
                cpu_pump_rpm: 2000,
                gpu_pump_rpm: 2000,
            })
        }

        fn set_duty(&mut self, mode: HardwareFanMode, duty: u8) -> Result<(), DeviceError> {
            self.commands.lock().unwrap().push((mode, duty));
            if self.fail_writes {
                Err(DeviceError::Timeout)
            } else {
                Ok(())
            }
        }
    }

    type WriteLog = std::sync::Arc<std::sync::Mutex<Vec<(HardwareFanMode, u8)>>>;

    fn spawn_mock(fail_writes: bool) -> (WorkerHandle, WriteLog) {
        let commands = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let device = MockDevice {
            fail_writes,
            commands: commands.clone(),
        };
        let (publisher, _) = Publisher::new(SystemTime::now());
        let (sender, receiver) = mpsc::channel();
        let handle = publisher.handle(sender);
        std::thread::spawn(move || run(device, Duration::from_millis(5), receiver, publisher));
        (handle, commands)
    }

    #[tokio::test]
    async fn fixed_mode_writes_fixed_duty_once_and_preserves_hysteresis() {
        let (mut handle, commands) = spawn_mock(false);
        tokio::time::sleep(Duration::from_millis(12)).await;
        let snapshot = handle.set_mode(FanMode::Fixed).await.unwrap();
        assert_eq!(snapshot.mode, FanMode::Fixed);
        let writes = commands.lock().unwrap().len();
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(commands.lock().unwrap().len(), writes);
        assert_eq!(snapshot.last_applied.unwrap().duty, 40);
        handle.set_mode(FanMode::Adaptive).await.unwrap();
        handle.shutdown().await.unwrap();
        assert_eq!(
            commands.lock().unwrap().last(),
            Some(&(HardwareFanMode::Fixed, 40))
        );
    }

    #[tokio::test]
    async fn failed_fixed_transition_stays_adaptive() {
        let (mut handle, _) = spawn_mock(true);
        assert!(matches!(
            handle.set_mode(FanMode::Fixed).await,
            Err(WorkerError::WriteFailed)
        ));
        assert_eq!(handle.snapshot().mode, FanMode::Adaptive);
        handle.shutdown().await.unwrap_err();
    }

    #[tokio::test]
    async fn rejects_mode_changes_after_shutdown() {
        let (mut handle, _) = spawn_mock(false);
        handle.shutdown().await.unwrap();
        assert!(matches!(
            handle.set_mode(FanMode::Fixed).await,
            Err(WorkerError::Unavailable)
        ));
    }

    #[test]
    fn mode_change_does_not_rebroadcast_an_old_observation() {
        let mut device = MockDevice {
            fail_writes: false,
            commands: std::sync::Arc::default(),
        };
        let (mut publisher, _) = Publisher::new(SystemTime::now());
        let handle = publisher.handle(mpsc::channel().0);
        let mut events = handle.subscribe();
        let snapshot = change_mode(
            &mut device,
            &mut publisher,
            &mut FanMode::Adaptive,
            FanMode::Fixed,
        );
        assert_eq!(snapshot.sequence, 0);
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn publisher_provides_latest_snapshot_and_bounded_events() {
        let (mut publisher, snapshots) = Publisher::new(SystemTime::now());
        let handle = publisher.handle(mpsc::channel().0);
        let mut events = handle.subscribe();
        for sequence in 1..=100 {
            let mut snapshot = publisher.current();
            snapshot.sequence = sequence;
            snapshot.observed_at = Some(SystemTime::now());
            snapshot.last_error = Some(state::error("sample", "new observation"));
            publisher.publish_observation(snapshot);
        }
        assert_eq!(snapshots.borrow().sequence, 100);
        assert!(matches!(
            events.try_recv(),
            Err(broadcast::error::TryRecvError::Lagged(_))
        ));
        assert_eq!(events.try_recv().unwrap().sequence, 37);
    }
}
