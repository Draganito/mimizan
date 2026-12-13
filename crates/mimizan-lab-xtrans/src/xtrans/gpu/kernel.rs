//! The sums of one stage of the transform, written out value by value.
//!
//! A stage of radix `R` turns `R` values into the `R` sums
//! `X[k] = Σ_j x[j]·v^(j·k)`, `v` the `R`-th root of one. Written as that
//! sum they are `R²` products of complex numbers, out of an array the
//! card has to index. Here they are a list of steps, each a value from
//! values before it, and far fewer of them:
//!
//! - a radix with factors is two shorter transforms and a turn between
//!   them (`X[k2 + r2·k1] = Σ_j0 v^(j0·k2)·Y_j0[k2]·u^(j0·k1)`, `Y_j0` the
//!   transform of every `r1`-th value from `j0` on and `u` the `r1`-th
//!   root of one), down to 2, 4 and the odd primes;
//! - an odd prime pairs the values `j` and `R − j`, whose roots are
//!   conjugates: with `a_j` their sum and `b_j` their difference,
//!   `X[k] = x0 + Σ a_j·cos + i·Σ b_j·sin` and `X[R − k]` the same with
//!   the other sign, so a pair of sums costs products with real numbers
//!   only, and half as many;
//! - a turn by a quarter is no product at all.
//!
//! The list is what the shader is written from ([`Kernel::text`]) and,
//! in the tests, what is run against the sum itself.

use std::f64::consts::TAU;

/// A value from values before it. A value is named by its number: the
/// stage's `R` inputs first, then the steps in their order.
#[derive(Clone, Debug)]
enum Step {
    Add(usize, usize),
    Sub(usize, usize),
    /// Times `i`.
    Quarter(usize),
    /// The first, if there is one, and the others each times a real
    /// number.
    Mix(Option<usize>, Vec<(f64, usize)>),
    /// Times the complex number `(re, im)`.
    Times(usize, f64, f64),
}

/// The steps from a stage's inputs to its sums.
pub struct Kernel {
    radix: usize,
    steps: Vec<Step>,
    sums: Vec<usize>,
}

impl Kernel {
    /// The transform of `radix` values with `exp(+2πi·j·k/radix)`: the one
    /// back, not yet divided by the length.
    pub fn new(radix: usize) -> Kernel {
        let mut kernel = Kernel { radix, steps: Vec::new(), sums: Vec::new() };
        let inputs: Vec<usize> = (0..radix).collect();
        kernel.sums = kernel.transform(&inputs);
        kernel
    }

    fn step(&mut self, step: Step) -> usize {
        self.steps.push(step);
        self.radix + self.steps.len() - 1
    }

    /// `v` times `exp(2πi·e/n)`.
    fn turned(&mut self, v: usize, e: usize, n: usize) -> usize {
        let e = e % n;
        if e == 0 {
            return v;
        }
        if (4 * e).is_multiple_of(n) {
            return match 4 * e / n {
                1 => self.step(Step::Quarter(v)),
                2 => self.step(Step::Mix(None, vec![(-1.0, v)])),
                _ => {
                    let quarter = self.step(Step::Quarter(v));
                    self.step(Step::Mix(None, vec![(-1.0, quarter)]))
                }
            };
        }
        let turn = TAU * e as f64 / n as f64;
        self.step(Step::Times(v, turn.cos(), turn.sin()))
    }

    /// The sums of the values `x`.
    fn transform(&mut self, x: &[usize]) -> Vec<usize> {
        let n = x.len();
        match n {
            0 | 1 => return x.to_vec(),
            2 => return vec![self.step(Step::Add(x[0], x[1])), self.step(Step::Sub(x[0], x[1]))],
            4 => {
                let (s0, d0) = (self.step(Step::Add(x[0], x[2])), self.step(Step::Sub(x[0], x[2])));
                let (s1, d1) = (self.step(Step::Add(x[1], x[3])), self.step(Step::Sub(x[1], x[3])));
                let q = self.step(Step::Quarter(d1));
                return vec![
                    self.step(Step::Add(s0, s1)),
                    self.step(Step::Add(d0, q)),
                    self.step(Step::Sub(s0, s1)),
                    self.step(Step::Sub(d0, q)),
                ];
            }
            _ => {}
        }
        let first = if n.is_multiple_of(4) { 4 } else { (2..=n).find(|f| n.is_multiple_of(*f)).unwrap_or(n) };
        if first == n {
            // An odd prime, in pairs.
            let half = (n - 1) / 2;
            let pairs: Vec<(usize, usize)> = (1..=half)
                .map(|j| (self.step(Step::Add(x[j], x[n - j])), self.step(Step::Sub(x[j], x[n - j]))))
                .collect();
            let mut out = vec![0; n];
            out[0] = self.step(Step::Mix(Some(x[0]), pairs.iter().map(|&(a, _)| (1.0, a)).collect()));
            for k in 1..=half {
                let turn = |j: usize| TAU * ((j * k) % n) as f64 / n as f64;
                let even = pairs.iter().enumerate().map(|(j, &(a, _))| (turn(j + 1).cos(), a)).collect();
                let odd = pairs.iter().enumerate().map(|(j, &(_, b))| (turn(j + 1).sin(), b)).collect();
                let even = self.step(Step::Mix(Some(x[0]), even));
                let odd = self.step(Step::Mix(None, odd));
                let odd = self.step(Step::Quarter(odd));
                out[k] = self.step(Step::Add(even, odd));
                out[n - k] = self.step(Step::Sub(even, odd));
            }
            return out;
        }
        // Every `first`-th value from each of the first `first` on, each
        // sum turned by its place, and the transform across them.
        let rest = n / first;
        let mut turned = Vec::new();
        for j0 in 0..first {
            let every: Vec<usize> = (0..rest).map(|j1| x[j0 + first * j1]).collect();
            let sums = self.transform(&every);
            let sums: Vec<usize> =
                sums.iter().enumerate().map(|(k2, &v)| self.turned(v, j0 * k2, n)).collect();
            turned.push(sums);
        }
        let mut out = vec![0; n];
        for k2 in 0..rest {
            let across: Vec<usize> = turned.iter().map(|sums| sums[k2]).collect();
            for (k1, v) in self.transform(&across).into_iter().enumerate() {
                out[k2 + rest * k1] = v;
            }
        }
        out
    }

    fn name(&self, v: usize) -> String {
        if v < self.radix {
            format!("x{v}")
        } else {
            format!("t{}", v - self.radix)
        }
    }

    /// The steps as lines of WGSL, the inputs being `x0`, `x1` … of
    /// `vec2<f32>`.
    pub fn text(&self) -> Vec<String> {
        // A number as WGSL takes it wherever a value may stand.
        let number = |v: f64| {
            let text = format!("{:?}", v as f32);
            if v < 0.0 {
                format!("({text})")
            } else {
                text
            }
        };
        self.steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                let value = match step {
                    Step::Add(a, b) => format!("{} + {}", self.name(*a), self.name(*b)),
                    Step::Sub(a, b) => format!("{} - {}", self.name(*a), self.name(*b)),
                    Step::Quarter(a) => {
                        let a = self.name(*a);
                        format!("vec2<f32>(-{a}.y, {a}.x)")
                    }
                    Step::Mix(first, others) => {
                        let mut parts: Vec<String> = first.iter().map(|v| self.name(*v)).collect();
                        for &(by, v) in others {
                            parts.push(if by == 1.0 {
                                self.name(v)
                            } else {
                                format!("{} * {}", number(by), self.name(v))
                            });
                        }
                        parts.join(" + ")
                    }
                    Step::Times(a, re, im) => {
                        let (a, re, im) = (self.name(*a), number(*re), number(*im));
                        format!("vec2<f32>({re} * {a}.x - {im} * {a}.y, {re} * {a}.y + {im} * {a}.x)")
                    }
                };
                format!("let t{i} = {value};")
            })
            .collect()
    }

    /// The names of the sums, `X[0]` first.
    pub fn sums(&self) -> Vec<String> {
        self.sums.iter().map(|&v| self.name(v)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustfft::num_complex::Complex;

    type C64 = Complex<f64>;

    impl Kernel {
        /// The sums of `x`, step by step.
        fn run(&self, x: &[C64]) -> Vec<C64> {
            let mut values = x.to_vec();
            for step in &self.steps {
                let v = match step {
                    Step::Add(a, b) => values[*a] + values[*b],
                    Step::Sub(a, b) => values[*a] - values[*b],
                    Step::Quarter(a) => C64::new(-values[*a].im, values[*a].re),
                    Step::Mix(first, others) => {
                        let first = first.map_or(C64::new(0.0, 0.0), |v| values[v]);
                        others.iter().fold(first, |sum, &(by, v)| sum + values[v] * by)
                    }
                    Step::Times(a, re, im) => values[*a] * C64::new(*re, *im),
                };
                values.push(v);
            }
            self.sums.iter().map(|&v| values[v]).collect()
        }
    }

    /// The steps give the sum they stand for, at every radix a stage may
    /// have, and far fewer products than the sum has.
    #[test]
    fn the_steps_are_the_sum() {
        for radix in 1..=36 {
            let x: Vec<C64> = (0..radix)
                .map(|j| C64::new((0.7 * j as f64 + 0.3).sin(), (1.3 * j as f64 - 0.2).cos() * 1.5))
                .collect();
            let kernel = Kernel::new(radix);
            let sums = kernel.run(&x);
            assert_eq!(sums.len(), radix);
            for (k, sum) in sums.iter().enumerate() {
                let direct: C64 = x
                    .iter()
                    .enumerate()
                    .map(|(j, v)| v * C64::from_polar(1.0, TAU * ((j * k) % radix) as f64 / radix as f64))
                    .sum();
                assert!((sum - direct).norm() < 1e-12, "radix {radix}, sum {k}: {sum} and {direct}");
            }
            assert_eq!(kernel.text().len(), kernel.steps.len());
            assert_eq!(kernel.sums().len(), radix);
        }
        // What a stage of 11 costs: 25 products of a value with a real
        // number for each of the two kinds of sum, where the sum as it
        // stands has 121 of two complex numbers.
        let products = |radix: usize| -> usize {
            Kernel::new(radix)
                .steps
                .iter()
                .map(|step| match step {
                    Step::Mix(_, others) => others.iter().filter(|(by, _)| by.abs() != 1.0).count(),
                    Step::Times(..) => 2,
                    _ => 0,
                })
                .sum()
        };
        assert_eq!(products(11), 50);
        assert_eq!(products(8), 4);
        assert_eq!(products(4), 0);
    }
}
