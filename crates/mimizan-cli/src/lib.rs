//! The Bayer demosaics the desktop runs.
//!
//! Mimizan, AMaZE, RCD, LMMSE, DCB and DHT are computed as a Bayer file
//! opens. Markesteijn is the X-Trans alternative, written out as the linear DNG.
pub mod amaze;
pub mod bayer;
pub mod dcb;
pub mod dht;
pub mod lmmse;
pub mod markesteijn;
pub mod rcd;
