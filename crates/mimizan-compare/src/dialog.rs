//! The two file dialogs: where each opens and what Open lists.

use egui_file_dialog::{FileDialog, OpeningMode};
use std::path::{Path, PathBuf};

/// Extensions the darkroom lists as a RAW file. The dialog matches them
/// without caring about case; *All files* stays, for a name it does not know.
const RAW_EXTENSIONS: &[&str] = &[
    "nef", "nrw", "dng", "cr2", "cr3", "crw", "arw", "srf", "sr2", "raf", "rw2", "pef", "orf", "erf", "mef",
    "mos", "iiq", "3fr", "fff", "kdc", "dcr", "dcs", "mrw", "x3f", "tfr", "ari", "srw", "raw",
];

pub(crate) fn tool_dialog() -> FileDialog {
    FileDialog::new().opening_mode(OpeningMode::AlwaysInitialDir)
}

/// Where the program dialog starts: the folder of the choice, then
/// `Program Files` on Windows, then home.
pub(crate) fn tool_directory(current: &Path) -> PathBuf {
    if let Some(parent) = current.parent() {
        if !parent.as_os_str().is_empty() && parent.is_dir() {
            return parent.to_path_buf();
        }
    }
    if let Some(programs) = std::env::var_os("ProgramFiles") {
        let programs = PathBuf::from(programs);
        if programs.is_dir() {
            return programs;
        }
    }
    dialog_directory(Path::new(""))
}

pub(crate) fn file_dialog() -> FileDialog {
    FileDialog::new()
        .opening_mode(OpeningMode::AlwaysInitialDir)
        .default_file_filter("RAW")
        .add_file_filter("RAW", egui_file_dialog::Filter::new(is_raw_path))
}

/// Where Open starts. A typed or open file uses its folder. Otherwise home,
/// and the working directory when there is no home.
pub(crate) fn dialog_directory(path: &Path) -> PathBuf {
    if path.is_dir() {
        return path.to_path_buf();
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && parent.is_dir() {
            return parent.to_path_buf();
        }
    }
    if let Some(home) = mimizan_core::home::home_dir().filter(|home| home.is_dir()) {
        return home;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub(crate) fn is_raw_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXTENSIONS.iter().any(|ext| e.eq_ignore_ascii_case(ext)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raw_name_is_case_insensitive_and_a_jpeg_is_not() {
        assert!(is_raw_path(Path::new("/photos/DSC_100.NEF")));
        assert!(is_raw_path(Path::new("shot.raf")));
        assert!(is_raw_path(Path::new("plate.dng")));
        assert!(!is_raw_path(Path::new("plate.jpg")));
        assert!(!is_raw_path(Path::new("noext")));
    }

    #[test]
    fn the_dialog_opens_beside_the_file() {
        let dir = std::env::temp_dir().join(format!("mimizan-compare-open-{}", std::process::id()));
        let _ = std::fs::create_dir(&dir);
        let file = dir.join("DSC.NEF");
        assert_eq!(dialog_directory(&file), dir);
        assert_eq!(dialog_directory(&dir), dir);
        assert!(dialog_directory(Path::new("")).is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
