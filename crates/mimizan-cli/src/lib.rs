//! The Bayer demosaics the desktop runs, and an X-Trans mosaic opened in memory.
//!
//! AMaZE, RCD, LMMSE, DCB and DHT are computed as a Bayer file opens.
//! Markesteijn is the X-Trans alternative, written out as the linear DNG
//! of a RAF. A mosaic DNG is demosaiced as it opens and left as it is.
pub mod amaze;
pub mod dcb;
pub mod dht;
pub mod lmmse;
pub mod markesteijn;
pub mod rcd;
pub mod xtrans_dng;
