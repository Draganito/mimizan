//! Opt-in desktop preview. The existing geometry and stroke rasteriser are
//! authoritative. Keep the linear planes and settled exposure masks on
//! the device across grade/time changes; during painting send only the
//! touched mask rectangle. No export, recipe or X-Trans state lives here.

use super::*;
use anyhow::{ensure, Result};
use bytemuck::{Pod, Zeroable};

mod compute;
mod process;
pub(crate) use process::{serve, ARG};

// Bounded even for a very large 1:1 window: at most 128 MB per binding,
// and at most 62,500 groups of 128 invocations. Larger tiles stay on CPU.
const MAX_PIXELS: usize = 8_000_000;

/// The header travels between two instances of the same binary. Its
/// layout is also the storage buffer at binding zero of paper.wgsl.
#[derive(Default, Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Params {
    width: u32,
    height: u32,
    channels: u32,
    slot: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    gains: [f32; 4],
    film: u32,
    srgb: u32,
    mask: u32,
    upload: u32,
    span: f32,
    film_light: f32,
    gamma: f32,
    above_steps: f32,
    show_words: u32,
    pass_len: u32,
    encode_len: u32,
    tables: u32,
}

impl Params {
    fn validate(&self) -> Result<()> {
        ensure!(self.slot < 2 && matches!(self.channels, 1 | 4));
        ensure!(u64::from(self.width) * u64::from(self.height) <= MAX_PIXELS as u64);
        ensure!(self.w > 0 && self.h > 0 && self.w <= self.width && self.h <= self.height);
        ensure!(self.x <= self.width - self.w && self.y <= self.height - self.h);
        ensure!(self.upload <= 1 && self.mask <= 2 && self.tables <= 1);
        ensure!(self.show_words == TABLE_SLOTS as u32 / 4);
        ensure!((2..=65536).contains(&self.pass_len) && (2..=65536).contains(&self.encode_len));
        Ok(())
    }

    fn bytes(&self) -> usize {
        (self.w * self.h * self.channels) as usize
    }
}

struct Frame {
    params: Params,
    linear: Vec<f32>,
    times: Vec<[f32; 2]>,
    tables: Vec<u32>,
}

/// The image and the 1:1 tile have separate resident buffers. A partial
/// upload replaces the mask, so it cannot be reused for a full frame.
#[derive(Default)]
struct Resident {
    linear: bool,
    strokes: Option<Vec<Stroke>>,
}

struct Input<'a> {
    gray: &'a Plane,
    rgb: Option<&'a [Plane; 3]>,
    gains: [f64; 4],
    field: Option<&'a Field>,
    strokes: &'a [Stroke],
    table: &'a ToneTable,
    rect: DetailRect,
    slot: usize,
}

impl Input<'_> {
    fn channels(&self) -> usize {
        if self.rgb.is_some() {
            4
        } else {
            1
        }
    }

    fn plane(&self, channel: usize) -> &Plane {
        if channel == 0 {
            self.gray
        } else {
            &self.rgb.unwrap()[channel - 1]
        }
    }

    fn frame(&self, cached: &mut Resident, send_tables: bool) -> Result<Frame> {
        let (width, height) = (self.gray.width, self.gray.height);
        let DetailRect { x, y, w, h } = self.rect;
        let channels = self.channels();
        let paper = self.table.timed.as_ref().unwrap();
        let (soft, hard, encode) = paper.preview_passes();
        let (span, film) = paper.preview_scale();
        let full = w == width && h == height;
        let mask = if self.field.is_none() {
            0
        } else if full && cached.strokes.as_deref() == Some(self.strokes) {
            1
        } else {
            2
        };
        let params = Params {
            width: width as u32,
            height: height as u32,
            channels: channels as u32,
            slot: self.slot as u32,
            x: x as u32,
            y: y as u32,
            w: w as u32,
            h: h as u32,
            gains: self.gains.map(|v| v as f32),
            film: film.is_some() as u32,
            srgb: (!self.table.screen.is_print()) as u32,
            mask,
            upload: (!cached.linear) as u32,
            span: span as f32,
            film_light: film.unwrap_or_default() as f32,
            gamma: paper::NEGATIVE_GAMMA as f32,
            above_steps: ABOVE_STEPS as f32,
            show_words: (self.table.show.len() / 4) as u32,
            pass_len: soft.len() as u32,
            encode_len: encode.len() as u32,
            tables: send_tables as u32,
        };
        params.validate()?;
        let mut linear = Vec::new();
        if !cached.linear {
            linear.resize(width * height * channels, 0.0);
            linear.par_chunks_mut(width * channels).enumerate().for_each(|(row, dst)| {
                for c in 0..channels {
                    let data = self.plane(c).row(row);
                    for (j, &v) in data.iter().enumerate() {
                        dst[j * channels + c] = v as f32;
                    }
                }
            });
            cached.linear = true;
        }
        let mut times = Vec::new();
        if mask == 2 {
            times.resize(w * h, [1.0; 2]);
            let plain = self.field.and_then(|f| f.locally_plain(x, y, w, h));
            let field = plain.as_ref().or(self.field);
            times.par_chunks_mut(w).enumerate().for_each(|(j, dst)| {
                let line = FieldRow::varying(field, y + j, x, x + w);
                for (i, out) in dst.iter_mut().enumerate() {
                    let t = line.at(x + i);
                    *out = [t.soft as f32, t.hard as f32];
                }
            });
            cached.strokes = full.then(|| self.strokes.to_vec());
        }
        let mut tables = Vec::new();
        if send_tables {
            tables.reserve(self.table.show.len() / 4 + soft.len() + hard.len() + encode.len());
            tables.extend(self.table.show.as_chunks::<4>().0.iter().copied().map(u32::from_le_bytes));
            for pass in [soft, hard, encode] {
                tables.extend_from_slice(bytemuck::cast_slice(pass));
            }
        }
        Ok(Frame { params, linear, times, tables })
    }

    /// Compare the first frame's calibration strip in full and every
    /// subsequent dispatch at evenly spaced samples, including its ends.
    fn verify(&self, bytes: &[u8], step: usize) -> Result<()> {
        let DetailRect { x, y, w, h } = self.rect;
        let channels = self.channels();
        ensure!(bytes.len() == w * h * channels, "Incomplete GPU image");
        let timed = Timed::new(self.table);
        for i in (0..w * h).step_by(step).chain(std::iter::once(w * h - 1)) {
            let (sx, sy) = (x + i % w, y + i / w);
            let time = self.field.map_or(Times::UNIT, |f| f.row(sy).at(sx));
            for c in 0..channels {
                let cpu = timed.show_fresh(self.plane(c).at(sx, sy) * self.gains[c], time);
                let gpu = bytes[i * channels + c];
                ensure!(cpu.abs_diff(gpu) <= 1, "GPU differs from CPU at {sx},{sy}: {gpu} vs {cpu}");
            }
        }
        Ok(())
    }
}

fn self_test(card: &mut compute::Card) -> Result<()> {
    let mut ramp = Plane::zeros(257, 1);
    for (i, v) in ramp.data.iter_mut().enumerate() {
        *v = (i as f64 / 128.0).powi(4);
    }
    let table = ToneTable::build_on(&Tone::paper().compile(), Screen(GrayTrc::Gamma(2.2)));
    let input = Input {
        gray: &ramp,
        rgb: None,
        gains: [1.0; 4],
        field: None,
        strokes: &[],
        table: &table,
        rect: DetailRect { x: 0, y: 0, w: 257, h: 1 },
        slot: 0,
    };
    let mut resident = Resident::default();
    let frame = input.frame(&mut resident, true)?;
    input.verify(&card.run(&frame)?, 1)?;
    // Verify the separate-light path as well as the fast shared lookup.
    let strokes = [Stroke::Card {
        x: -0.45,
        y: 0.0,
        angle: 0.0,
        travel: 0.8,
        feather: 0.03,
        stops: 1.25,
        light: burn::Light::Soft,
    }];
    let field = Field::new(&strokes, burn::normalize(257, 1));
    let input = Input { strokes: &strokes, field: field.as_ref(), ..input };
    input.verify(&card.run(&input.frame(&mut resident, false)?)?, 1)
}

type PreviewKey = (ShownKey, Weights, Option<PlateWeights>);
type Faces = (Vec<u8>, Option<Vec<u8>>);

#[derive(Default)]
pub(crate) struct PreviewGpu {
    enabled: bool,
    helper: Option<process::Helper>,
    failed: Option<String>,
    bypass: Option<&'static str>,
    preview_key: Option<PreviewKey>,
    resident: [Resident; 2],
    calibration: Option<(Tone, Screen)>,
}

impl PreviewGpu {
    pub fn enable(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        *self = Self { enabled, ..Default::default() };
        true
    }

    pub fn status(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        if let Some(why) = &self.failed {
            return Some(format!("CPU: {why}"));
        }
        if let Some(why) = self.bypass {
            return Some(format!("CPU: {why}"));
        }
        self.helper.as_ref().map(|h| h.name.clone())
    }

    pub fn invalidate_tile(&mut self) {
        self.resident[1] = Resident::default();
        // A pan may reuse the held tile and paint only its gaps on the
        // CPU. A full GPU dispatch below replaces this status.
        self.bypass = Some("pan");
    }

    /// Releasing an image must not automatically retry a broken driver.
    pub fn forget_image(&mut self) -> Self {
        Self { enabled: self.enabled, failed: self.failed.take(), ..Default::default() }
    }

    fn ready(&self) -> bool {
        self.enabled && self.failed.is_none()
    }

    fn draw(&mut self, input: Input<'_>, tone: &Tone) -> Option<Faces> {
        self.bypass = if input.table.timed.is_none() {
            Some("legacy curve")
        } else if input.gray.data.len() > MAX_PIXELS {
            Some("large window")
        } else {
            None
        };
        if self.bypass.is_some() {
            return None;
        }
        let render = || -> Result<Vec<u8>> {
            if self.helper.is_none() {
                self.helper = Some(process::Helper::start()?);
            }
            let key = (tone.clone(), input.table.screen);
            let frame =
                input.frame(&mut self.resident[input.slot], self.calibration.as_ref() != Some(&key))?;
            let pixels = self.helper.as_ref().unwrap().render(frame)?;
            input.verify(&pixels, (input.rect.w * input.rect.h / 128).max(1))?;
            self.calibration = Some(key);
            Ok(pixels)
        };
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(render)) {
            Ok(Ok(pixels)) if input.rgb.is_none() => Some((pixels, None)),
            Ok(Ok(pixels)) => {
                let mut gray = Vec::with_capacity(pixels.len() / 4);
                let mut rgb = Vec::with_capacity(gray.capacity() * 3);
                for px in pixels.as_chunks::<4>().0 {
                    gray.push(px[0]);
                    rgb.extend_from_slice(&px[1..]);
                }
                Some((gray, Some(rgb)))
            }
            failure => {
                self.failed = Some(match failure {
                    Ok(Err(e)) => e.to_string(),
                    _ => "GPU preview stopped".into(),
                });
                self.helper = None;
                None
            }
        }
    }

    pub fn preview(
        &mut self,
        stages: &mut PreviewStages,
        s: &Session,
        v: &ViewParams,
        table: &ToneTable,
        patch: Option<DetailRect>,
    ) -> Option<PreviewImage> {
        if !self.ready() {
            return None;
        }
        let plate = v.plate.filter(|_| !s.is_mono());
        let key = (PreviewStages::key(s, v), v.weights, plate.map(|p| p.weights));
        if self.preview_key != Some(key) {
            self.resident[0] = Resident::default();
            self.preview_key = Some(key);
        }
        let field = preview_field(stages, s, v);
        stages.mixed(s, v);
        if let Some(p) = plate {
            stages.plate(s, v, &p.weights);
        }
        let gray = &stages.mixed.as_ref()?.1;
        let rgb = plate.and_then(|_| stages.plate.as_ref().map(|(_, planes)| planes));
        let (width, height) = (gray.width, gray.height);
        let input = Input {
            gray,
            rgb,
            gains: gains(v, table),
            field: field.as_ref(),
            strokes: &v.burns,
            table,
            rect: patch.unwrap_or(DetailRect { x: 0, y: 0, w: width, h: height }),
            slot: 0,
        };
        let (gray, pixels) = self.draw(input, &v.tone)?;
        let hist_rgb = match (plate, rgb, &pixels, patch) {
            (Some(p), Some(planes), Some(bytes), None) => Some(if table.screen.is_print() {
                rgb_histograms(bytes)
            } else {
                plate_histograms(planes, v.place, p.lamps, table, field.as_ref())
            }),
            _ => None,
        };
        Some(PreviewImage { width, height, rotation: v.rotation, gray, rgb: pixels, hist_rgb, patch })
    }

    pub fn tile(
        &mut self,
        t: &LinearTile,
        v: &ViewParams,
        recipe: Option<&Recipe>,
        table: &ToneTable,
        patch: Option<DetailRect>,
    ) -> Option<DetailImage> {
        if !self.ready() {
            return None;
        }
        let field = t.field(v, recipe);
        let input = Input {
            gray: &t.gray,
            rgb: t.rgb.as_ref().filter(|_| v.plate.is_some()),
            gains: gains(v, table),
            field: field.as_ref(),
            strokes: recipe.map_or(&v.burns, |r| &r.burns),
            table,
            rect: patch.unwrap_or(DetailRect { x: 0, y: 0, w: t.gray.width, h: t.gray.height }),
            slot: 1,
        };
        let (gray, rgb) = self.draw(input, &v.tone)?;
        Some(DetailImage { ask: t.ask, gray, rgb, patch })
    }
}

fn gains(v: &ViewParams, table: &ToneTable) -> [f64; 4] {
    let [r, g, b] = v.plate.map_or([0.0; 3], |p| p.lamps);
    [0.0, r, g, b].map(|l| table.gain(v.place + l))
}

#[cfg(test)]
mod tests {
    use super::*;
    use burn::{Light, Tip};

    #[test]
    fn off_and_failed_devices_leave_the_reference_path_available() {
        let mut gpu = PreviewGpu::default();
        assert!(!gpu.ready() && gpu.status().is_none());
        assert!(gpu.enable(true));
        assert!(gpu.ready() && gpu.helper.is_none());
        gpu.failed = Some("device lost".into());
        assert!(!gpu.ready() && !gpu.enable(true));
        assert_eq!(gpu.status().as_deref(), Some("CPU: device lost"));
        gpu = gpu.forget_image();
        assert!(!gpu.enable(true) && !gpu.ready());
        assert_eq!(gpu.status().as_deref(), Some("CPU: device lost"));
        assert!(gpu.enable(false));
        assert!(gpu.enable(true) && gpu.ready());
    }

    #[test]
    fn paper_shader_matches_cpu_for_both_lamps_hand_card_and_live_patches() {
        let mut card = match compute::Card::open(true) {
            Ok(card) => card,
            Err(e) if std::env::var_os("MIMIZAN_TEST_CARD").is_some() => panic!("{e}"),
            Err(e) => {
                eprintln!("No compute adapter: {e}");
                return;
            }
        };
        eprintln!("Darkroom shader: {}", card.name);
        self_test(&mut card).unwrap();
        let (w, h) = (133, 79);
        let plane = |k: usize| {
            Plane::from_vec(
                w,
                h,
                (0..w * h)
                    .map(|i| {
                        let x = ((i * k) % 1031) as f64 / 730.0;
                        x.powi(4) - 0.00001
                    })
                    .collect(),
            )
        };
        let gray = plane(17);
        let rgb = [plane(1), plane(7), plane(53)];
        let hand = Stroke::Hand {
            tip: Tip { rx: 0.12, ry: 0.08, angle: 19.0, feather: 0.04 },
            stops: -1.25,
            light: Light::Both,
            points: vec![[-0.25, 0.0], [0.25, 0.09]],
        };
        let edge = |light, stops, angle| Stroke::Card {
            x: -0.1,
            y: -0.15,
            angle,
            travel: 0.25,
            feather: 0.08,
            stops,
            light,
        };
        let strokes = [hand, edge(Light::Soft, 2.5, 40.0), edge(Light::Hard, -1.25, 120.0)];
        let full = DetailRect { x: 0, y: 0, w, h };
        let patch = DetailRect { x: 3, y: 10, w: 85, h: 43 };
        let mut checked = 0;
        for (slot, colour) in [None, Some(&rgb)].into_iter().enumerate() {
            let mut cache = Resident::default();
            for (soft, hard, film, screen) in [
                (0.0, 0.0, false, Screen::PRINT),
                (-2.0, 1.5, true, Screen(GrayTrc::Srgb)),
                (2.0, -2.0, false, Screen(GrayTrc::Srgb)),
                (1.5, 1.5, true, Screen::PRINT),
            ] {
                let tone = Tone::Paper(paper::SplitGrade::new(soft, hard).on_film(film));
                let table = ToneTable::build_on(&tone.compile(), screen);
                for (count, rect) in [(0, full), (1, full), (3, full), (3, full), (3, patch), (3, full)] {
                    let burns = &strokes[..count];
                    let field = Field::new(burns, burn::normalize(w, h));
                    let input = Input {
                        gray: &gray,
                        rgb: colour,
                        gains: [1.0, 0.75, 1.25, 4.0],
                        field: field.as_ref(),
                        strokes: burns,
                        table: &table,
                        rect,
                        slot,
                    };
                    let reuse = cache.strokes.as_deref() == Some(burns) && rect == full;
                    let frame = input.frame(&mut cache, count == 0).unwrap();
                    if reuse {
                        assert!(frame.times.is_empty());
                    }
                    if count > 0 {
                        assert!(frame.linear.is_empty() && frame.tables.is_empty());
                    }
                    let mut pixels = card.run(&frame).unwrap();
                    input.verify(&pixels, 1).unwrap();
                    checked += pixels.len();
                    pixels[0] ^= 128;
                    assert!(input.verify(&pixels, 1).is_err());
                }
            }
        }
        eprintln!("Compared {checked} channel values against the CPU (tolerance 1/255)");
    }
}
