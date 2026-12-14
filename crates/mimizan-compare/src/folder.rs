//! The work folder beside the RAW, and whether what it holds can be read
//! again.

use std::path::{Path, PathBuf};

/// The finished pictures were made by this view. An older folder is
/// developed again, because those files went through the paper.
const VIEW: &str = "srgb-matrix-2";

/// Ends the marker of a folder whose pictures were not all written.
pub(crate) const UNFINISHED: &str = "\nunfinished";

/// What a work folder was developed from: the view, and the RAW's name,
/// length and date. Two files of one stem share the folder, and a RAW can
/// be replaced by another of its name.
pub(crate) fn stamp_of(raw: &Path) -> String {
    let name = raw.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let meta = std::fs::metadata(raw).ok();
    let length = meta.as_ref().map_or(0, std::fs::Metadata::len);
    let date = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{VIEW}\n{name}\n{length}\n{date}")
}

/// What a work folder still holds of the file being opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kept {
    /// Nothing to read: no marker, another file's pictures, an older
    /// view, or *Develop again*.
    Nothing,
    /// The plate of this file. The pictures were not all written.
    Plate,
    /// Every picture that is there.
    All,
}

/// Whether Develop writes the folder over.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Again {
    /// A second open reads what is already there.
    Read,
    /// *Develop again* writes the pictures over.
    Over,
}

pub(crate) fn kept(marker: Option<&str>, stamp: &str, again: Again) -> Kept {
    match marker {
        _ if again == Again::Over => Kept::Nothing,
        Some(text) if text == stamp => Kept::All,
        Some(text) if text.strip_suffix(UNFINISHED) == Some(stamp) => Kept::Plate,
        _ => Kept::Nothing,
    }
}

/// What a development that was cut off left behind: a tool's linear file,
/// and a file this program had not finished writing.
pub(crate) fn clear_leftovers(work: &Path) {
    let Ok(entries) = std::fs::read_dir(work) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // A RawTherapee profile and the mask beside the negative are written
        // for the tool and never read again. Older versions left them here.
        if name.ends_with(".linear.tif")
            || name.ends_with(".part")
            || name.ends_with(".pp3")
            || name == "negative.mask.tif"
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The pictures of a folder nothing is kept of: every TIFF, and the name
/// of the graphics card beside one. A development writes the pane it was
/// asked for and the rivals, and then marks the folder as this file's.
/// A picture of another path that stayed, of the file the folder was
/// made from before, of an older view or of the program before *Develop
/// again*, would be read as this file's the next time that path is
/// chosen.
pub(crate) fn clear_pictures(work: &Path) {
    let Ok(entries) = std::fs::read_dir(work) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".tif") || name == CARD_NAME {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The file that names the graphics card `xtrans-card.tif` was made on.
pub(crate) const CARD_NAME: &str = "xtrans-card.txt";

/// The status for a work folder that could not be made: the folder, the
/// system's reason, and that the pictures are kept beside the RAW.
pub(crate) fn cannot_make(work: &Path, err: &std::io::Error) -> String {
    format!("{} cannot be made: {err}. The loupe keeps its pictures beside the RAW.", work.display())
}

/// `<stem>.mimizan-compare` beside the RAW. The stem is the file's own
/// name, bytes and all: two files that are not UTF-8 do not share a folder.
pub(crate) fn work_dir(raw: &Path) -> PathBuf {
    let mut name = raw.file_stem().map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(".mimizan-compare");
    let parent = raw.parent().unwrap_or_else(|| Path::new("."));
    parent.join(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::scratch;

    /// The folder is read only for the file it was developed from. The
    /// same name with another length or date, another file of the same
    /// stem, and an older view are developed; a folder that was not
    /// finished keeps its plate and no more.
    #[test]
    fn a_work_folder_is_read_only_for_the_file_it_was_made_from() {
        let dir = scratch("stamp");
        let nef = dir.join("photo.NEF");
        let dng = dir.join("photo.DNG");
        std::fs::write(&nef, b"one").unwrap();
        std::fs::write(&dng, b"one").unwrap();
        assert_eq!(work_dir(&nef), work_dir(&dng), "one folder for both");
        assert_eq!(work_dir(&nef).file_name().and_then(|n| n.to_str()), Some("photo.mimizan-compare"));
        let stamp = stamp_of(&nef);
        assert_ne!(stamp, stamp_of(&dng));
        assert_eq!(kept(Some(&stamp), &stamp, Again::Read), Kept::All);
        assert_eq!(kept(Some(&stamp), &stamp, Again::Over), Kept::Nothing, "Develop again");
        assert_eq!(kept(Some(&format!("{stamp}{UNFINISHED}")), &stamp, Again::Read), Kept::Plate);
        assert_eq!(kept(Some(&stamp_of(&dng)), &stamp, Again::Read), Kept::Nothing);
        assert_eq!(kept(Some(VIEW), &stamp, Again::Read), Kept::Nothing, "a folder of 0.20.15");
        assert_eq!(kept(None, &stamp, Again::Read), Kept::Nothing);
        std::fs::write(&nef, b"another picture").unwrap();
        assert_eq!(kept(Some(&stamp), &stamp_of(&nef), Again::Read), Kept::Nothing, "the RAW was replaced");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two files whose names are not text each get the folder of their own stem.
    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_utf8_keeps_its_own_work_folder() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("stem");
        let raw = |byte: u8| {
            let mut name = std::ffi::OsString::from("shot");
            name.push(std::ffi::OsStr::from_bytes(&[byte]));
            name.push(".NEF");
            dir.join(name)
        };
        let first = work_dir(&raw(0xff));
        let second = work_dir(&raw(0xfe));
        assert_ne!(first, second);
        assert_eq!(first.file_name().unwrap().as_bytes(), b"shot\xff.mimizan-compare");
        assert_eq!(second.file_name().unwrap().as_bytes(), b"shot\xfe.mimizan-compare");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_work_folder_that_cannot_be_made_names_the_folder_and_the_reason() {
        let dir = scratch("nowork");
        let work = work_dir(&dir.join("photo.NEF"));
        std::fs::write(&work, b"not a directory").unwrap();
        let err = std::fs::create_dir_all(&work).unwrap_err();
        let said = cannot_make(&work, &err);
        assert_eq!(
            said,
            format!("{} cannot be made: {err}. The loupe keeps its pictures beside the RAW.", work.display())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_a_cut_off_development_left_is_cleared_and_the_pictures_stay() {
        let dir = scratch("leftovers");
        for name in [
            "rcd.linear.tif",
            "amaze.tif.part",
            "rt_rcd.pp3",
            "negative.mask.tif",
            "rcd.tif",
            "negative.tif",
            "view.txt",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        clear_leftovers(&dir);
        let mut left: Vec<_> =
            std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["negative.tif", "rcd.tif", "view.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Where nothing is kept, no picture stays: one of a path that is not
    /// developed now would be read as this file's later. What is not a
    /// picture of the loupe's stays.
    #[test]
    fn a_folder_nothing_is_kept_of_holds_no_picture() {
        let dir = scratch("pictures");
        for name in [
            "mimizan.tif",
            "negative.tif",
            "mimizan-amaze.tif",
            "xtrans.tif",
            "xtrans-card.tif",
            "xtrans-card.txt",
            "mk3.tif",
            "rcd.tif",
            "x4.tif",
            "view.txt",
            "notes.txt",
        ] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        clear_pictures(&dir);
        let mut left: Vec<_> =
            std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["notes.txt", "view.txt"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
