//! The drives the Windows contact sheet can open.
//!
//! The breadcrumb ends at the drive letter, so the letter itself lists the
//! other letters. The query runs on a thread: a volume that does not answer
//! must not hold the window. The thread tells Windows not to raise the
//! "please insert a disk" dialog.
//!
//! On any other system this module only keeps the pure helpers the tests use.

#![allow(unsafe_code)]
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

/// One volume the menu can open. `root` is `C:\`. `letter` is `C:`.
/// `label` is the name Windows has for it, or empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub root: PathBuf,
    pub letter: String,
    pub label: String,
}

/// `C:`, or `C:  Photos` when the volume has a name.
pub fn volume_line(letter: &str, label: &str) -> String {
    let label = label.trim();
    if label.is_empty() {
        letter.to_string()
    } else {
        format!("{letter}  {label}")
    }
}

/// The menu, letters in order. `current` stays in the list before a scan
/// has named it, so the open drive can always be chosen.
pub fn menu_volumes(found: &[Volume], current: Option<&str>) -> Vec<Volume> {
    let mut out = found.to_vec();
    if let Some(letter) = current.map(|c| c.trim().trim_end_matches(['\\', '/']).to_ascii_uppercase()) {
        let known = out.iter().any(|v| v.letter.eq_ignore_ascii_case(&letter));
        if !known {
            out.push(Volume { root: PathBuf::from(format!("{letter}\\")), letter, label: String::new() });
        }
    }
    out.sort_by_key(|volume| volume.letter.to_ascii_uppercase());
    out
}

/// `C:` for `C:\Roll`. A UNC path has none.
pub fn drive_letter(path: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        match path.components().next()? {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(byte) | Prefix::VerbatimDisk(byte) => {
                    Some(format!("{}:", (byte as char).to_ascii_uppercase()))
                }
                _ => None,
            },
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

/// `C:\` is a drive root. A folder on it is not, and a UNC share is not.
pub fn is_drive_root(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut components = path.components();
        let Some(Component::Prefix(prefix)) = components.next() else { return false };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return false;
        }
        matches!(components.next(), Some(Component::RootDir)) && components.next().is_none()
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

/// Drive kinds, the values `GetDriveTypeW` returns.
const DRIVE_UNKNOWN: u32 = 0;
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

/// A fixed disk and a RAM disk are asked for their name. So are a removable
/// disk and a disc, and the answer is what says the medium is in. A network
/// drive is not asked: the call can wait on a server that is gone.
pub(crate) fn read_name(kind: u32) -> bool {
    matches!(kind, DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_RAMDISK | DRIVE_CDROM)
}

/// Whether the menu keeps a drive. `name_was_read` is false when the name
/// was not asked for, or the call failed. A fixed disk stays either way. A
/// removable one or a disc stays only when the call answered, so an empty
/// reader is not offered. A network drive stays, and its name is never
/// asked: that call can wait on a server that is gone.
pub(crate) fn keep_volume(kind: u32, name_was_read: bool) -> bool {
    match kind {
        DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => false,
        DRIVE_REMOVABLE | DRIVE_CDROM => name_was_read,
        DRIVE_FIXED | DRIVE_RAMDISK | DRIVE_REMOTE => true,
        // A kind this program does not know stays, as a fixed disk does.
        _ => true,
    }
}

/// Ask Windows and send the list twice: the letters first, then the same
/// list with empty readers gone and the names filled in. The receiver is
/// dropped when the window no longer wants it, and the thread ends at the
/// next send.
#[cfg(windows)]
pub fn scan(ctx: egui::Context) -> std::sync::mpsc::Receiver<Vec<Volume>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("mimizan-drives".into()).spawn(move || read_volumes(&tx, &ctx)).ok();
    rx
}

#[cfg(windows)]
fn read_volumes(tx: &std::sync::mpsc::Sender<Vec<Volume>>, ctx: &egui::Context) {
    silence_media_errors();
    let letters = logical_volumes();
    if tx.send(letters.clone()).is_err() {
        return;
    }
    ctx.request_repaint();
    let ready = letters
        .into_iter()
        .filter_map(|mut volume| {
            let kind = drive_kind(&volume.root);
            if read_name(kind) {
                let name = volume_name(&volume.root);
                if !keep_volume(kind, name.is_some()) {
                    return None;
                }
                volume.label = name.unwrap_or_default();
            } else if !keep_volume(kind, false) {
                return None;
            }
            Some(volume)
        })
        .collect();
    let _ = tx.send(ready);
    ctx.request_repaint();
}

#[cfg(windows)]
fn logical_volumes() -> Vec<Volume> {
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for index in 0..26u8 {
        if mask & (1u32 << index) == 0 {
            continue;
        }
        let letter = format!("{}:", char::from(b'A' + index));
        out.push(Volume { root: PathBuf::from(format!("{letter}\\")), letter, label: String::new() });
    }
    out
}

#[cfg(windows)]
fn drive_kind(root: &Path) -> u32 {
    let wide = wide_path(root);
    // SAFETY: `wide` is a null-terminated path of the drive root.
    unsafe { GetDriveTypeW(wide.as_ptr()) }
}

#[cfg(windows)]
fn volume_name(root: &Path) -> Option<String> {
    let wide = wide_path(root);
    let mut name = [0u16; 36];
    // SAFETY: `wide` is null-terminated, and `name` has room for the 32
    // characters a volume name may have, plus a null.
    let ok = unsafe {
        GetVolumeInformationW(
            wide.as_ptr(),
            name.as_mut_ptr(),
            name.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        return None;
    }
    let end = name.iter().position(|&unit| unit == 0).unwrap_or(name.len());
    Some(String::from_utf16_lossy(&name[..end]).trim().to_string())
}

#[cfg(windows)]
fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide
}

/// This thread only. A missing disc then fails the call instead of opening
/// the system dialog over the darkroom.
#[cfg(windows)]
fn silence_media_errors() {
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;
    // SAFETY: a null old-mode pointer is the documented way to discard it.
    unsafe {
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, std::ptr::null_mut());
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        name_len: u32,
        serial: *mut u32,
        max_component: *mut u32,
        flags: *mut u32,
        file_system: *mut u16,
        file_system_len: u32,
    ) -> i32;
    fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::{keep_volume, menu_volumes, read_name, volume_line, Volume};
    use std::path::PathBuf;

    fn volume(letter: &str, label: &str) -> Volume {
        Volume {
            root: PathBuf::from(format!("{letter}\\")),
            letter: letter.to_string(),
            label: label.to_string(),
        }
    }

    #[test]
    fn drive_line_keeps_the_letter_and_adds_the_name() {
        assert_eq!(volume_line("D:", ""), "D:");
        assert_eq!(volume_line("D:", "   "), "D:");
        assert_eq!(volume_line("D:", " Photos "), "D:  Photos");
    }

    #[test]
    fn drive_menu_keeps_the_open_letter_until_the_scan() {
        let menu = menu_volumes(&[], Some("d:"));
        assert_eq!(menu, vec![volume("D:", "")]);
    }

    #[test]
    fn drive_menu_lists_each_letter_once_and_in_order() {
        let found = vec![volume("E:", "Archive"), volume("C:", "Windows")];
        let menu = menu_volumes(&found, Some("c:"));
        assert_eq!(menu.len(), 2);
        assert_eq!(menu[0].letter, "C:");
        assert_eq!(menu[0].label, "Windows");
        assert_eq!(menu[1].letter, "E:");
    }

    #[test]
    fn drive_kind_keeps_a_fixed_disk_and_drops_an_empty_reader() {
        use super::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_NO_ROOT_DIR, DRIVE_REMOTE, DRIVE_REMOVABLE};
        assert!(read_name(DRIVE_FIXED));
        assert!(!read_name(DRIVE_REMOTE));
        assert!(keep_volume(DRIVE_FIXED, false));
        assert!(keep_volume(DRIVE_REMOTE, false));
        assert!(!keep_volume(DRIVE_NO_ROOT_DIR, true));
        assert!(!keep_volume(DRIVE_REMOVABLE, false));
        assert!(keep_volume(DRIVE_REMOVABLE, true));
        assert!(!keep_volume(DRIVE_CDROM, false));
        assert!(keep_volume(DRIVE_CDROM, true));
    }

    #[cfg(windows)]
    #[test]
    fn drive_root_is_the_letter_and_nothing_under_it() {
        use super::{drive_letter, is_drive_root};
        use std::path::Path;
        assert!(is_drive_root(Path::new(r"C:\")));
        assert!(!is_drive_root(Path::new(r"C:\Roll")));
        assert_eq!(drive_letter(Path::new(r"D:\Roll\file.ORF")), Some("D:".into()));
        assert!(drive_letter(Path::new(r"\\server\share\roll")).is_none());
        assert!(!is_drive_root(Path::new(r"\\server\share")));
    }
}
