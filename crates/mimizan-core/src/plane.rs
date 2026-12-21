//! Row-major f64 image plane.

/// A single-channel image, row-major, `f64` per sample.
///
/// The fields are public so that the hot loops can run over `data` directly;
/// the invariant `data.len() == width * height` is kept by every constructor
/// and must be kept by anyone who replaces `data`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    /// Samples, row `y` at `data[y * width..(y + 1) * width]`.
    pub data: Vec<f64>,
}

impl Plane {
    /// A plane of zeros. Panics only if `width * height` overflows `usize`.
    pub fn zeros(width: usize, height: usize) -> Self {
        let n = width.checked_mul(height).expect("plane dimensions overflow usize");
        Self { width, height, data: vec![0.0; n] }
    }

    /// Wrap a buffer whose length the caller has already made right; for
    /// data of unknown provenance use `try_from_vec`. Panics on a mismatch.
    pub fn from_vec(width: usize, height: usize, data: Vec<f64>) -> Self {
        match Self::try_from_vec(width, height, data) {
            Ok(p) => p,
            Err(e) => panic!("{e}"),
        }
    }

    /// The buffer must be exactly `width * height` samples. A mismatch is an
    /// error, so a short mask or a bad decode does not abort the process.
    pub fn try_from_vec(width: usize, height: usize, data: Vec<f64>) -> crate::Result<Self> {
        let Some(n) = width.checked_mul(height) else {
            return Err(crate::Error::Invalid(format!("plane {width}×{height} does not fit")));
        };
        if data.len() != n {
            return Err(crate::Error::Invalid(format!(
                "plane is {width}×{height} ({n} samples) but the buffer has {}",
                data.len()
            )));
        }
        Ok(Self { width, height, data })
    }

    /// Sample at `(x, y)`; bounds-checked like the slice it reads.
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f64 {
        self.data[y * self.width + x]
    }

    /// Store `v` at `(x, y)`; bounds-checked like the slice it writes.
    #[inline]
    pub fn set(&mut self, x: usize, y: usize, v: f64) {
        self.data[y * self.width + x] = v;
    }

    /// Row `y` as a slice of `width` samples.
    pub fn row(&self, y: usize) -> &[f64] {
        &self.data[y * self.width..(y + 1) * self.width]
    }

    /// Row `y` as a mutable slice of `width` samples.
    pub fn row_mut(&mut self, y: usize) -> &mut [f64] {
        &mut self.data[y * self.width..(y + 1) * self.width]
    }
}

/// Planes that are handed out and taken back, so that a run of filter
/// passes over windows of one size writes into the same memory again
/// and does not ask the allocator for a fresh plane each time.
///
/// A plane from [`Pool::take`] holds whatever its last user left in it.
/// Whoever takes one writes every sample before reading any; a debug
/// build fills it with NaN, so a sample read too early shows in a test.
/// The pool keeps what it is given until it is dropped.
#[derive(Default)]
pub(crate) struct Pool {
    idle: std::sync::Mutex<Vec<Vec<f64>>>,
    /// Planes out now, and the most there were at once.
    #[cfg(test)]
    out: std::sync::Mutex<(usize, usize)>,
}

impl Pool {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A `width×height` plane with samples that mean nothing yet. The
    /// smallest idle buffer that holds it is used; without one it is new.
    pub(crate) fn take(&self, width: usize, height: usize) -> Plane {
        let n = width.checked_mul(height).expect("plane dimensions overflow usize");
        let found = {
            let mut idle = self.idle.lock().expect("pool");
            let best = idle
                .iter()
                .enumerate()
                .filter(|(_, v)| v.capacity() >= n)
                .min_by_key(|(_, v)| v.capacity())
                .map(|(i, _)| i);
            // None holds it: the largest goes, so the pool does not grow
            // by a plane each time the windows get larger.
            let gone =
                best.or_else(|| idle.iter().enumerate().max_by_key(|(_, v)| v.capacity()).map(|(i, _)| i));
            gone.map(|i| idle.swap_remove(i))
        };
        #[cfg(test)]
        {
            let mut out = self.out.lock().expect("pool");
            out.0 += 1;
            out.1 = out.1.max(out.0);
        }
        let data = match found {
            Some(mut v) if v.capacity() >= n => {
                if v.len() > n {
                    v.truncate(n);
                } else {
                    v.resize(n, 0.0);
                }
                if cfg!(debug_assertions) {
                    v.fill(f64::NAN);
                }
                v
            }
            // Zeroed pages from the system, touched first by whoever writes.
            _ => vec![0.0; n],
        };
        Plane { width, height, data }
    }

    /// Hand `plane` back for the next [`Pool::take`].
    pub(crate) fn give(&self, plane: Plane) {
        #[cfg(test)]
        {
            let mut out = self.out.lock().expect("pool");
            out.0 = out.0.saturating_sub(1);
        }
        self.idle.lock().expect("pool").push(plane.data);
    }

    /// The most planes that were out at once.
    #[cfg(test)]
    pub(crate) fn most_out(&self) -> usize {
        self.out.lock().expect("pool").1
    }
}

#[cfg(test)]
mod tests {
    use super::{Plane, Pool};

    /// A plane given back is the memory of the next one of its size, a
    /// smaller one fits into it, and a larger one replaces it: the pool
    /// holds one buffer after all three.
    #[test]
    fn the_pool_hands_the_same_memory_out_again() {
        let pool = Pool::new();
        let a = pool.take(40, 30);
        assert_eq!((a.width, a.height, a.data.len()), (40, 30, 1200));
        let at = a.data.as_ptr();
        pool.give(a);
        let b = pool.take(40, 30);
        assert_eq!(b.data.as_ptr(), at);
        pool.give(b);
        let c = pool.take(20, 10);
        assert_eq!((c.data.as_ptr(), c.data.len()), (at, 200));
        pool.give(c);
        let d = pool.take(80, 60);
        assert_eq!(d.data.len(), 4800);
        assert_eq!(pool.idle.lock().unwrap().len(), 0);
        pool.give(d);
        assert_eq!(pool.idle.lock().unwrap().len(), 1);
        assert_eq!(pool.most_out(), 1);
        // Two out at once are two buffers.
        let (e, f) = (pool.take(8, 8), pool.take(8, 8));
        assert_ne!(e.data.as_ptr(), f.data.as_ptr());
        assert_eq!(pool.most_out(), 2);
    }

    #[test]
    fn a_short_buffer_is_an_error() {
        let err = Plane::try_from_vec(2, 2, vec![1.0]).unwrap_err();
        assert!(err.to_string().contains("2×2"), "{err}");
        assert!(err.to_string().contains("has 1"), "{err}");
    }
}
