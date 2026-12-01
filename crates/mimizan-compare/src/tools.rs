//! The two programs the rivals are developed with, and where the choice
//! is kept.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Which of the two rival programs a button is choosing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WhichTool {
    RawTherapee,
    Dcraw,
}

impl WhichTool {
    pub(crate) fn name(self) -> &'static str {
        match self {
            WhichTool::RawTherapee => "rawtherapee-cli",
            WhichTool::Dcraw => "dcraw_emu",
        }
    }
}

/// The programs the rivals are run with. An empty path means the name on
/// the path.
#[derive(Clone, Default)]
pub(crate) struct Tools {
    rawtherapee: PathBuf,
    dcraw: PathBuf,
}

impl Tools {
    pub(crate) fn get(&self, which: WhichTool) -> &Path {
        match which {
            WhichTool::RawTherapee => &self.rawtherapee,
            WhichTool::Dcraw => &self.dcraw,
        }
    }

    pub(crate) fn set(&mut self, which: WhichTool, path: PathBuf) {
        match which {
            WhichTool::RawTherapee => self.rawtherapee = path,
            WhichTool::Dcraw => self.dcraw = path,
        }
    }

    pub(crate) fn rawtherapee(&self) -> &Path {
        program(&self.rawtherapee, WhichTool::RawTherapee.name())
    }

    pub(crate) fn dcraw(&self) -> &Path {
        program(&self.dcraw, WhichTool::Dcraw.name())
    }
}

fn program<'a>(chosen: &'a Path, name: &'a str) -> &'a Path {
    if chosen.as_os_str().is_empty() {
        Path::new(name)
    } else {
        chosen
    }
}

/// Where the choice is kept: with the darkroom's settings. An installed
/// program cannot write beside itself.
fn tools_file() -> Option<PathBuf> {
    Some(mimizan_core::home::settings_dir()?.join("compare.tools"))
}

/// Where versions up to 0.20.15 kept it: beside the program.
fn old_tools_file() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("mimizan-compare.tools"))
}

pub(crate) fn load_tools() -> Tools {
    [tools_file(), old_tools_file()]
        .into_iter()
        .flatten()
        .find_map(|path| std::fs::read_to_string(path).ok())
        .map(|text| decode_tools(&text))
        .unwrap_or_default()
}

pub(crate) fn save_tools(tools: &Tools) -> Result<()> {
    let path = tools_file().context("there is no settings folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    mimizan_core::outfile::write_bytes(&path, encode_tools(&tools.rawtherapee, &tools.dcraw).as_bytes())?;
    Ok(())
}

fn encode_tools(rawtherapee: &Path, dcraw: &Path) -> String {
    let mut out = String::new();
    if !rawtherapee.as_os_str().is_empty() {
        out.push_str("rawtherapee-cli=");
        out.push_str(&rawtherapee.display().to_string());
        out.push('\n');
    }
    if !dcraw.as_os_str().is_empty() {
        out.push_str("dcraw_emu=");
        out.push_str(&dcraw.display().to_string());
        out.push('\n');
    }
    out
}

fn decode_tools(text: &str) -> Tools {
    let mut tools = Tools::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let path = PathBuf::from(value);
        match key {
            "rawtherapee-cli" => tools.rawtherapee = path,
            "dcraw_emu" => tools.dcraw = path,
            _ => {}
        }
    }
    tools
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_program_is_read_back_and_an_empty_one_is_the_name() {
        let rt = Path::new("C:/Program Files/RawTherapee/5.11/rawtherapee-cli.exe");
        let dcraw = Path::new("D:/libraw/bin/dcraw_emu.exe");
        let text = encode_tools(rt, dcraw);
        let tools = decode_tools(&text);
        assert_eq!(tools.rawtherapee(), rt);
        assert_eq!(tools.dcraw(), dcraw);
        let only = decode_tools("dcraw_emu=D:/libraw/bin/dcraw_emu.exe\n");
        assert_eq!(only.rawtherapee(), Path::new("rawtherapee-cli"));
        assert_eq!(only.dcraw(), dcraw);
        assert_eq!(decode_tools("").rawtherapee(), Path::new("rawtherapee-cli"));
        assert_eq!(decode_tools("").dcraw(), Path::new("dcraw_emu"));
    }

    #[test]
    fn a_program_path_may_contain_an_equals_sign() {
        let rt = Path::new("/opt/RawTherapee=5.11/rawtherapee-cli");
        let dcraw = Path::new("D:/libraw/bin=emu/dcraw_emu.exe");
        let tools = decode_tools(&encode_tools(rt, dcraw));
        assert_eq!(tools.rawtherapee(), rt);
        assert_eq!(tools.dcraw(), dcraw);
    }
}
