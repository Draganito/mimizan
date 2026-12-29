//! Mimizan Lab desktop: open a RAW, judge the luminance estimate interactively,
//! export the negative or a print. The program is GPL-3.0-or-later. The
//! separation lives in `mimizan-core`.
//!
//! On Windows this is a windowed program: a double click does not open a
//! console. The command-line program stays a console program.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
// `unsafe` stays denied. `drives` allows it for the kernel32 calls that
// list the Windows volumes. Nothing else may use it.
#![deny(unsafe_code)]

// The demosaics of others are translations of code under the GPL, and
// its authors have not agreed to a store's terms. A window that sells
// holds none of them.
#[cfg(all(feature = "store", feature = "ports"))]
compile_error!(
    "the `store` feature is the purchase and is built without `ports`: \
     cargo build -p mimizan-gui --no-default-features --features store"
);

use std::sync::Arc;

mod app;
mod browser;
mod brush;
mod cpu;
mod drives;
mod edit;
mod filter_strip;
mod fuji;
mod guide;
mod histogram;
mod lamp_bar;
mod paper_strip;
mod session;
mod software;
mod toolbar;
mod unlock;
mod worker;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The release workflow supplies the validated tag suffix at compile time.
/// Store and bundle versions stay numeric.
fn window_title() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let rc = option_env!("MIMIZAN_RC").unwrap_or_default();
    let debug = if cfg!(debug_assertions) { " debug" } else { "" };
    format!("Mimizan Lab {version}{rc}{debug}")
}

/// The letter M. The same drawing is the window icon, the Linux theme icon
/// and the Apple icon.
fn app_icon() -> Arc<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../../../dist/icons/mimizan-256.png"))
        .expect("embedded application icon")
        .into_rgba8();
    let (width, height) = image.dimensions();
    Arc::new(egui::IconData { rgba: image.into_raw(), width, height })
}

fn main() -> eframe::Result {
    // The helper uses stdout exclusively for framed replies. Run before
    // logging, preferences, window creation or any photograph is opened.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(session::gpu::ARG)) {
        if let Err(e) = session::gpu::serve() {
            eprintln!("Darkroom preview: {e}");
        }
        return Ok(());
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let initial = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    // `MIMIZAN_WINDOW=1600x1000` overrides the initial size (unattended
    // screenshots).
    let size = std::env::var("MIMIZAN_WINDOW")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            let size = [w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?];
            // The window manager rejects NaN, zero or absurd sizes.
            size.iter().all(|v| v.is_finite() && (320.0..=16384.0).contains(v)).then_some(size)
        })
        .unwrap_or([1360.0, 860.0]);
    // Fits a 1366x768 laptop at scale 1 and an HiDPI screen at scale 2;
    // the panels float, scroll and can be moved, Ctrl+/- zooms the whole UI.
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size(size)
        .with_min_inner_size([820.0, 560.0])
        .with_title(window_title())
        .with_icon(app_icon())
        // Must match dist/mimizan-gui.desktop, or GNOME shows a generic
        // mark in the dock while the launcher still has the letter M.
        .with_app_id("mimizan-gui");
    // `MIMIZAN_WINDOW_BARE=1` leaves the frame off and holds the size
    // (unattended screenshots). A window manager shrinks a framed window
    // until the frame fits the screen, and GNOME maximizes one that can be
    // resized and covers most of it: the capture is then not the size
    // `MIMIZAN_WINDOW` asked for. Smallest and largest size are both set,
    // or the window still counts as one that can be resized.
    if std::env::var_os("MIMIZAN_WINDOW_BARE").is_some() {
        viewport = viewport
            .with_decorations(false)
            .with_resizable(false)
            .with_min_inner_size(size)
            .with_max_inner_size(size);
    }
    // `mut` is only used on Windows, where the renderer is switched to DirectX 12.
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    // OpenGL is not part of Windows. The Store test is a virtual machine
    // without an OpenGL driver, and the window then closes at once.
    // DirectX 12 is part of Windows: the graphics card when there is one,
    // the built-in software renderer when there is not.
    #[cfg(target_os = "windows")]
    {
        options.renderer = eframe::Renderer::Wgpu;
        let mut wgpu = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
        wgpu.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        options.wgpu_options.wgpu_setup = eframe::egui_wgpu::WgpuSetup::CreateNew(wgpu);
    }
    eframe::run_native("Mimizan Lab", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, initial)))))
}
