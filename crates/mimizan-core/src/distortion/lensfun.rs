//! The lensfun XML database: cameras, lenses, distortion at a focal length.

use super::{centred, Model, Profile, Source};
use crate::decode::RawFrame;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub fn from_database(dir: &Path, frame: &RawFrame) -> Option<Profile> {
    if !dir.is_dir() {
        return None;
    }
    let db = cached(dir)?;
    let cam = db
        .camera(&frame.clean_make, &frame.clean_model)
        .or_else(|| db.camera(&frame.make, &frame.model))
        .or_else(|| db.camera(&frame.clean_make, &frame.model))
        .or_else(|| db.camera(&frame.make, &frame.clean_model));
    let lens_name = frame.exposure.lens.as_deref().unwrap_or("");
    if lens_name.is_empty() || lens_name == "----" {
        return None;
    }
    let crop = cam.map(|c| c.crop).unwrap_or(1.0);
    let mount = cam.map(|c| c.mount.as_str()).unwrap_or("");
    let lens = db.lens(lens_name, crop, mount)?;
    let focal = frame.exposure.focal_mm.filter(|f| *f > 0.0).unwrap_or(lens.min_focal);
    let model = lens.distortion_at(focal)?;
    Some(centred(
        Source::Lensfun,
        lens.models.first().cloned(),
        Some(focal),
        frame.width,
        frame.height,
        model,
    ))
}

struct Database {
    cameras: Vec<Camera>,
    lenses: Vec<Lens>,
}

struct Camera {
    makers: Vec<String>,
    models: Vec<String>,
    mount: String,
    crop: f64,
}

struct Lens {
    #[allow(dead_code)]
    makers: Vec<String>,
    models: Vec<String>,
    mounts: Vec<String>,
    crop: f64,
    min_focal: f64,
    dist: Vec<(f64, Model)>,
}

impl Lens {
    fn distortion_at(&self, focal: f64) -> Option<Model> {
        if self.dist.is_empty() {
            return None;
        }
        if self.dist.len() == 1 || focal <= self.dist[0].0 {
            return Some(self.dist[0].1.clone());
        }
        if focal >= self.dist[self.dist.len() - 1].0 {
            return Some(self.dist[self.dist.len() - 1].1.clone());
        }
        for pair in self.dist.windows(2) {
            let (f0, m0) = &pair[0];
            let (f1, m1) = &pair[1];
            if focal <= *f1 {
                let t = if (f1 - f0).abs() < 1e-9 { 0.0 } else { (focal - f0) / (f1 - f0) };
                return Some(lerp_model(m0, m1, t));
            }
        }
        Some(self.dist[self.dist.len() - 1].1.clone())
    }
}

fn lerp_model(a: &Model, b: &Model, t: f64) -> Model {
    match (a, b) {
        (Model::Ptlens { a: a0, b: b0, c: c0 }, Model::Ptlens { a: a1, b: b1, c: c1 }) => {
            Model::Ptlens { a: a0 + t * (a1 - a0), b: b0 + t * (b1 - b0), c: c0 + t * (c1 - c0) }
        }
        (Model::Poly3 { k1: k0 }, Model::Poly3 { k1: k1b }) => Model::Poly3 { k1: k0 + t * (k1b - k0) },
        (Model::Poly5 { k1: a0, k2: b0 }, Model::Poly5 { k1: a1, k2: b1 }) => {
            Model::Poly5 { k1: a0 + t * (a1 - a0), k2: b0 + t * (b1 - b0) }
        }
        _ => {
            if t < 0.5 {
                a.clone()
            } else {
                b.clone()
            }
        }
    }
}

fn cached(dir: &Path) -> Option<Arc<Database>> {
    static CACHE: Mutex<Option<(PathBuf, Arc<Database>)>> = Mutex::new(None);
    if let Ok(guard) = CACHE.lock() {
        if let Some((path, db)) = guard.as_ref() {
            if path == dir {
                return Some(db.clone());
            }
        }
    }
    let db = Arc::new(Database::load(dir)?);
    if let Ok(mut guard) = CACHE.lock() {
        *guard = Some((dir.to_path_buf(), db.clone()));
    }
    Some(db)
}

impl Database {
    fn load(dir: &Path) -> Option<Self> {
        let mut cameras = Vec::new();
        let mut lenses = Vec::new();
        let entries = std::fs::read_dir(dir).ok()?;
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("xml") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            parse_xml(&text, &mut cameras, &mut lenses);
        }
        (!cameras.is_empty() && !lenses.is_empty()).then_some(Self { cameras, lenses })
    }

    fn camera(&self, make: &str, model: &str) -> Option<&Camera> {
        let make_n = norm(make);
        let model_n = model_key(model);
        if model_n.is_empty() {
            return None;
        }
        let mut best: Option<(&Camera, i32)> = None;
        for cam in &self.cameras {
            let make_ok = make_n.is_empty()
                || cam.makers.iter().any(|k| {
                    let k = norm(k);
                    make_n == k || make_n.contains(&k) || k.contains(&make_n)
                });
            if !make_ok {
                continue;
            }
            for m in &cam.models {
                let key = model_key(m);
                let score = if key == model_n {
                    30
                } else if key.ends_with(&model_n) && model_n.len() >= 3 {
                    10
                } else {
                    continue;
                };
                if best.map(|(_, s)| score > s).unwrap_or(true) {
                    best = Some((cam, score));
                }
            }
        }
        best.map(|(c, _)| c)
    }

    fn lens(&self, name: &str, crop: f64, mount: &str) -> Option<&Lens> {
        let want = lens_key(name);
        let mut best: Option<(&Lens, i32)> = None;
        for lens in &self.lenses {
            let Some(score_name) = lens.models.iter().filter_map(|m| lens_score(&want, &lens_key(m))).max()
            else {
                continue;
            };
            let mut score = score_name;
            if (lens.crop - crop).abs() < 0.15 {
                score += 5;
            }
            if !mount.is_empty() && lens.mounts.iter().any(|m| m.eq_ignore_ascii_case(mount)) {
                score += 3;
            }
            if best.map(|(_, s)| score > s).unwrap_or(true) {
                best = Some((lens, score));
            }
        }
        best.map(|(l, _)| l)
    }
}

fn lens_score(want: &str, have: &str) -> Option<i32> {
    if want.is_empty() || have.is_empty() {
        return None;
    }
    if want == have {
        return Some(40);
    }
    if want.contains(have) || have.contains(want) {
        let shorter = want.len().min(have.len());
        if shorter >= 8 {
            return Some(20);
        }
    }
    None
}

fn model_key(s: &str) -> String {
    let n = norm(s);
    n.strip_prefix("nikon ").unwrap_or(&n).to_string()
}

fn lens_key(s: &str) -> String {
    norm(s).replace("nikkor", "nikon")
}

fn norm(s: &str) -> String {
    s.chars()
        .map(|c| if c == '_' || c == '-' { ' ' } else { c })
        .filter(|c| c.is_ascii_alphanumeric() || c.is_ascii_whitespace() || *c == '.')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
        .replace("corporation", "")
        .replace("corp", "")
        .trim()
        .to_string()
}

fn parse_xml(text: &str, cameras: &mut Vec<Camera>, lenses: &mut Vec<Lens>) {
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        if rest.starts_with("<camera>") || rest.starts_with("<camera ") {
            if let Some(end) = rest.find("</camera>") {
                cameras.push(parse_camera(&rest[..end]));
                rest = &rest[end + 9..];
                continue;
            }
        }
        if rest.starts_with("<lens>") || rest.starts_with("<lens ") {
            if let Some(end) = rest.find("</lens>") {
                if let Some(lens) = parse_lens(&rest[..end]) {
                    lenses.push(lens);
                }
                rest = &rest[end + 7..];
                continue;
            }
        }
        rest = &rest[1..];
    }
}

fn parse_camera(block: &str) -> Camera {
    Camera {
        makers: tags(block, "maker"),
        models: tags(block, "model"),
        mount: tag(block, "mount").unwrap_or_default(),
        crop: tag(block, "cropfactor").and_then(|s| s.parse().ok()).unwrap_or(1.0),
    }
}

fn parse_lens(block: &str) -> Option<Lens> {
    let mut dist = Vec::new();
    let mut rest = block;
    while let Some(i) = rest.find("<distortion ") {
        rest = &rest[i..];
        let end = rest.find("/>").or_else(|| rest.find('>'))?;
        let tag = &rest[..end];
        if let Some(d) = parse_distortion(tag) {
            dist.push(d);
        }
        rest = &rest[end..];
    }
    dist.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if dist.is_empty() {
        return None;
    }
    Some(Lens {
        makers: tags(block, "maker"),
        models: tags(block, "model"),
        mounts: tags(block, "mount"),
        crop: tag(block, "cropfactor").and_then(|s| s.parse().ok()).unwrap_or(1.0),
        min_focal: tag(block, "min_focal")
            .or_else(|| tag(block, "focal"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(50.0),
        dist,
    })
}

fn parse_distortion(tag: &str) -> Option<(f64, Model)> {
    let model = attr(tag, "model")?;
    let focal: f64 = attr(tag, "focal")?.parse().ok()?;
    let m = match model.as_str() {
        "ptlens" => Model::Ptlens { a: attr_f(tag, "a"), b: attr_f(tag, "b"), c: attr_f(tag, "c") },
        "poly3" => Model::Poly3 { k1: attr_f(tag, "k1") },
        "poly5" => Model::Poly5 { k1: attr_f(tag, "k1"), k2: attr_f(tag, "k2") },
        _ => return None,
    };
    Some((focal, m))
}

fn attr_f(tag: &str, name: &str) -> f64 {
    attr(tag, name).and_then(|s| s.parse().ok()).unwrap_or(0.0)
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let i = tag.find(&key)?;
    let rest = &tag[i + key.len()..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn tags(block: &str, name: &str) -> Vec<String> {
    let open = format!("<{name}");
    let close = format!("</{name}>");
    let mut out = Vec::new();
    let mut rest = block;
    while let Some(i) = rest.find(&open) {
        rest = &rest[i + open.len()..];
        let Some(gt) = rest.find('>') else { break };
        rest = &rest[gt + 1..];
        let Some(end) = rest.find(&close) else { break };
        out.push(rest[..end].trim().to_string());
        rest = &rest[end + close.len()..];
    }
    out
}

fn tag(block: &str, name: &str) -> Option<String> {
    tags(block, name).into_iter().next()
}
