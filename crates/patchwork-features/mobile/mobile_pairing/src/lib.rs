//! Patchwork's phone pairing screen, and the scanner that reads the pairing code off a QR code.

pub mod pairing;
pub mod scan;

pub use pairing::{PairingEvent, PairingScreen};
