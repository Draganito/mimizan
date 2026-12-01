//! What the tests of several modules share.

use crate::job::{Note, Out};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

pub(crate) fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimizan-compare-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn out_for_a_test() -> (Out, Receiver<Note>) {
    let (tx, rx) = mpsc::channel();
    let out = Out {
        tx,
        ctx: egui::Context::default(),
        stop: Arc::new(AtomicBool::new(false)),
        tools: Arc::new(AtomicUsize::new(0)),
    };
    (out, rx)
}
