//! The Bayer demosaics the desktop runs, and an X-Trans mosaic opened in memory.
//!
//! AMaZE, RCD, LMMSE, DCB and DHT are computed as a Bayer file opens.
//! Markesteijn is the X-Trans alternative, written out as the linear DNG
//! of a RAF. A mosaic DNG is demosaiced as it opens and left as it is.
//!
//! The six are translations of the code of others and are the `ports`
//! feature. A store package is built without it and holds none of them:
//! a Bayer file is the separation there, and X-Trans this program's own
//! demosaic.
#[cfg(feature = "ports")]
pub mod amaze;
#[cfg(feature = "ports")]
pub mod dcb;
#[cfg(feature = "ports")]
pub mod dht;
#[cfg(feature = "ports")]
pub mod lmmse;
#[cfg(feature = "ports")]
pub mod markesteijn;
#[cfg(feature = "ports")]
pub mod rcd;
pub mod xtrans_dng;
