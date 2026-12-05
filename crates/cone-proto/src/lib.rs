#![allow(clippy::useless_borrows_in_formatting)]

//! Versioned gRPC API and local Unix transport shared by Cone binaries.

pub mod transport;

pub mod v1 {
    tonic::include_proto!("cone.v1");
    include!(concat!(env!("OUT_DIR"), "/cone.v1.serde.rs"));
}

pub use pbjson_types::Timestamp;

pub fn timestamp(time: std::time::SystemTime) -> Timestamp {
    let duration = time
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .expect("system clock is before the Unix epoch");
    Timestamp {
        seconds: duration.as_secs() as i64,
        nanos: duration.subsec_nanos() as i32,
    }
}
