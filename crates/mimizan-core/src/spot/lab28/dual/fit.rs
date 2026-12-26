//! Small, dense trust-region fits for the transmission models. Accumulate the
//! normal equations directly: the largest system is only 10 by 10 and every
//! parameter has a prior. No per-pixel Jacobian matrix or external solver.

use std::array::from_fn;

type Vector<const N: usize> = [f64; N];
type Matrix<const N: usize> = [Vector<N>; N];

fn dot<const N: usize>(a: Vector<N>, b: Vector<N>) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm<const N: usize>(a: Vector<N>) -> f64 {
    dot(a, a).sqrt()
}

// Cholesky factorization. Only the lower triangle is used.
fn factor<const N: usize>(mut a: Matrix<N>, shift: f64) -> Option<Matrix<N>> {
    for i in 0..N {
        for j in 0..=i {
            let sum = a[i][..j].iter().zip(&a[j]).map(|(x, y)| x * y).sum::<f64>();
            if i == j {
                let diag = a[i][i] + shift - sum;
                if diag <= 0.0 || !diag.is_finite() {
                    return None;
                }
                a[i][i] = diag.sqrt();
            } else {
                a[i][j] = (a[i][j] - sum) / a[j][j];
            }
        }
    }
    Some(a)
}

fn solve<const N: usize>(l: &Matrix<N>, mut b: Vector<N>) -> Vector<N> {
    for i in 0..N {
        for j in 0..i {
            b[i] -= l[i][j] * b[j];
        }
        b[i] /= l[i][i];
    }
    for i in (0..N).rev() {
        for j in i + 1..N {
            b[i] -= l[j][i] * b[j];
        }
        b[i] /= l[i][i];
    }
    b
}

pub(super) fn plane(rows: impl Iterator<Item = ([f64; 3], f64, f64)>) -> Option<[f64; 3]> {
    let mut a = [[0.0; 3]; 3];
    let mut b = [0.0; 3];
    for (x, z, weight) in rows {
        for i in 0..3 {
            b[i] += weight * x[i] * z;
            for j in 0..=i {
                a[i][j] += weight * x[i] * x[j];
            }
        }
    }
    Some(solve(&factor(a, 0.0)?, b))
}

#[derive(Clone, Copy)]
pub(super) enum Loss {
    SoftL1,
    Cauchy,
}

pub(super) struct Model<const N: usize> {
    loss: Loss,
    cost: f64,
    gradient: Vector<N>,
    hessian: Matrix<N>,
}

impl<const N: usize> Model<N> {
    /// Robust cost and first and second derivatives in residual space.
    /// Negative curvature in Cauchy tails has no real least-squares weight.
    pub(super) fn add(&mut self, residual: f64, jac: Vector<N>) {
        let (cost, slope, curvature) = match self.loss {
            Loss::SoftL1 => {
                let t = (1.0 + residual * residual).sqrt();
                (t - 1.0, residual / t, 1.0 / (t * t * t))
            }
            Loss::Cauchy => {
                let z = (residual / 1.4).powi(2);
                let w = 1.0 / (1.0 + z);
                (0.98 * z.ln_1p(), residual * w, (1.0 - z) * w * w)
            }
        };
        self.cost += cost;
        for i in 0..N {
            self.gradient[i] += slope * jac[i];
            let a = curvature.max(f64::EPSILON) * jac[i];
            for (h, j) in self.hessian[i][..=i].iter_mut().zip(jac) {
                *h += a * j;
            }
        }
    }
}

struct Quadratic<const N: usize> {
    g: Vector<N>,
    h: Matrix<N>,
}

impl<const N: usize> Quadratic<N> {
    // Minimize the scaled quadratic on a ball. If the unconstrained minimum
    // is too far away, find the diagonal shift that places it on the sphere
    // by safeguarded Newton iterations on the reciprocal step length.
    fn step(&self, radius: f64, shift: &mut f64) -> Option<Vector<N>> {
        let rhs = self.g.map(|v| -v);
        let l = factor(self.h, 0.0)?;
        let p = solve(&l, rhs);
        let n = norm(p);
        if n <= radius {
            *shift = 0.0;
            return Some(p);
        }
        let mut lo = (n - radius) * n / dot(p, solve(&l, p));
        let mut hi = norm(rhs) / radius;
        for _ in 0..10 {
            if *shift < lo || *shift > hi {
                *shift = (lo * hi).sqrt().max(0.001 * hi);
            }
            let l = factor(self.h, *shift)?;
            let p = solve(&l, rhs);
            let n = norm(p);
            if n < radius {
                hi = *shift;
            }
            let correction = (n - radius) * n / dot(p, solve(&l, p));
            lo = lo.max(*shift + correction);
            *shift += n / radius * correction;
            if (n - radius).abs() < 0.01 * radius {
                break;
            }
        }
        let p = solve(&factor(self.h, *shift)?, rhs);
        let scale = radius / norm(p);
        Some(p.map(|v| v * scale))
    }

    fn value(&self, p: Vector<N>) -> f64 {
        dot(self.g, p) + 0.5 * dot(p, self.h.map(|row| dot(row, p)))
    }

    fn on_line(&self, start: Vector<N>, dir: Vector<N>, lo: f64, hi: f64) -> Vector<N> {
        let hd = self.h.map(|row| dot(row, dir));
        let t = (-(dot(self.g, dir) + dot(start, hd)) / dot(dir, hd)).clamp(lo, hi);
        from_fn(|i| start[i] + t * dir[i])
    }

    // When a step hits a bound, compare its interior truncation with a
    // reflected step and a steepest-descent step in the same metric.
    fn feasible(&self, p: Vector<N>, lo: Vector<N>, hi: Vector<N>, radius: f64, theta: f64) -> Vector<N> {
        let limits = |start: Vector<N>, dir: Vector<N>| -> Vector<N> {
            from_fn(|i| match dir[i] {
                v if v > 0.0 => (hi[i] - start[i]) / v,
                v if v < 0.0 => (lo[i] - start[i]) / v,
                _ => f64::INFINITY,
            })
        };
        let first = |a: Vector<N>| a.into_iter().fold(f64::INFINITY, f64::min);
        let hits = limits([0.0; N], p);
        let t = first(hits);
        if t >= 1.0 {
            return p;
        }
        let boundary = p.map(|x| x * t);
        let mut best = boundary.map(|x| x * theta);
        let dir = from_fn(|i| if hits[i] == t { -p[i] } else { p[i] });
        let a = dot(dir, dir);
        let b = dot(dir, boundary);
        let c = dot(boundary, boundary) - radius * radius;
        let sphere = ((b * b - a * c).max(0.0).sqrt() - b) / a;
        let bound = first(limits(boundary, dir));
        let end = if bound <= sphere { theta * bound } else { sphere };
        let begin = (1.0 - theta) * t / sphere.min(bound);
        if begin <= end {
            let reflected = self.on_line(boundary, dir, begin, end);
            if self.value(reflected) < self.value(best) {
                best = reflected;
            }
        }
        let downhill = self.g.map(|v| -v);
        let bound = first(limits([0.0; N], downhill));
        let sphere = radius / norm(downhill);
        let end = if bound < sphere { theta * bound } else { sphere };
        let descent = self.on_line([0.0; N], downhill, 0.0, end);
        if self.value(descent) < self.value(best) {
            descent
        } else {
            best
        }
    }
}

pub(super) struct Fit<const N: usize> {
    pub lower: Vector<N>,
    pub upper: Vector<N>,
    pub prior: Vector<N>,
    pub width: Vector<N>,
    pub loss: Loss,
    pub evaluations: usize,
}

impl<const N: usize> Fit<N> {
    pub(super) fn run(
        &self,
        mut x: Vector<N>,
        mut observations: impl FnMut(Vector<N>, &mut Model<N>),
    ) -> Option<Vector<N>> {
        let mut evaluate = |x: Vector<N>| {
            let mut m = Model { loss: self.loss, cost: 0.0, gradient: [0.0; N], hessian: [[0.0; N]; N] };
            observations(x, &mut m);
            for i in 0..N {
                let mut jac = [0.0; N];
                jac[i] = 1.0 / self.width[i];
                m.add((x[i] - self.prior[i]) / self.width[i], jac);
            }
            m
        };
        let mut model = evaluate(x);
        let mut radius = 0.0;
        let mut shift = 0.0;
        for _ in 1..self.evaluations {
            // Distance to the bound along the negative gradient. Scaling by
            // its square root lets the solver approach bounds continuously.
            let g = model.gradient;
            let distance: Vector<N> = from_fn(|i| {
                if g[i] < 0.0 {
                    self.upper[i] - x[i]
                } else if g[i] > 0.0 {
                    x[i] - self.lower[i]
                } else {
                    1.0
                }
            });
            let optimality = (0..N).map(|i| g[i].abs() * distance[i]).fold(0.0, f64::max);
            if optimality < 1e-8 {
                break;
            }
            let d = distance.map(f64::sqrt);
            if radius == 0.0 {
                radius = norm::<N>(from_fn(|i| x[i] / d[i]));
            }
            let q = Quadratic::<N> {
                g: from_fn(|i| d[i] * g[i]),
                h: from_fn(|i| {
                    from_fn(|j| {
                        d[i] * d[j] * model.hessian[i.max(j)][i.min(j)]
                            + if i == j { g[i].abs() } else { 0.0 }
                    })
                }),
            };
            let p = q.feasible(
                q.step(radius, &mut shift)?,
                from_fn(|i| (self.lower[i] - x[i]) / d[i]),
                from_fn(|i| (self.upper[i] - x[i]) / d[i]),
                radius,
                (1.0 - optimality).max(0.995),
            );
            let step: Vector<N> = from_fn(|i| d[i] * p[i]);
            let trial =
                from_fn(|i| (x[i] + step[i]).clamp(self.lower[i].next_up(), self.upper[i].next_down()));
            let candidate = evaluate(trial);
            let reduction = model.cost - candidate.cost;
            let predicted = -q.value(p);
            let ratio = if predicted > 0.0 { reduction / predicted } else { 0.0 };
            let done =
                (reduction < 1e-5 * model.cost && ratio > 0.25) || norm(step) < 1e-8 * (1e-8 + norm(x));
            if reduction > 0.0 {
                x = trial;
                model = candidate;
            }
            if done {
                break;
            }
            let previous = radius;
            if ratio < 0.25 {
                radius = norm(p) * 0.25;
            } else if ratio > 0.75 && norm(p) > 0.95 * radius {
                radius *= 2.0;
            }
            shift *= previous / radius;
        }
        Some(x)
    }
}
