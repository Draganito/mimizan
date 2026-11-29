//! The Bayer demosaics the desktop runs, and the one the bench measures.
//!
//! AMaZE, RCD and LMMSE are computed as a Bayer file opens. The bench in
//! the `mimizan` command still measures the least-squares demosaic.
pub mod amaze;
pub mod bayer2;
pub mod bayer_ls;
pub mod lmmse;
pub mod rcd;
