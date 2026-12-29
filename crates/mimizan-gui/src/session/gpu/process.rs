//! One child of the same executable per enabled preview worker. Only
//! linear samples, calibration and exposure masks travel over anonymous
//! pipes. The helper never opens a photograph, a recipe or the window.

use super::{compute::Card, Frame, Params};
use anyhow::{ensure, Context, Result};
use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

pub const ARG: &str = "--darkroom-preview-worker";

fn read_vec<T: bytemuck::Pod>(input: &mut impl Read, len: usize) -> Result<Vec<T>> {
    let mut v = vec![T::zeroed(); len];
    input.read_exact(bytemuck::cast_slice_mut(&mut v))?;
    Ok(v)
}

impl Frame {
    fn write(&self, out: &mut impl Write) -> Result<()> {
        out.write_all(bytemuck::bytes_of(&self.params))?;
        out.write_all(bytemuck::cast_slice(&self.linear))?;
        out.write_all(bytemuck::cast_slice(&self.times))?;
        out.write_all(bytemuck::cast_slice(&self.tables))?;
        out.flush()?;
        Ok(())
    }

    fn read(input: &mut impl Read) -> Result<Option<Self>> {
        let mut p = Params::default();
        let bytes = bytemuck::bytes_of_mut(&mut p);
        if input.read(&mut bytes[..1])? == 0 {
            return Ok(None);
        }
        input.read_exact(&mut bytes[1..])?;
        p.validate()?;
        let linear = read_vec(input, (p.upload * p.width * p.height * p.channels) as usize)?;
        let times = read_vec(input, if p.mask == 2 { (p.w * p.h) as usize } else { 0 })?;
        let tables = read_vec(input, (p.tables * (p.show_words + 2 * p.pass_len + p.encode_len)) as usize)?;
        Ok(Some(Self { params: p, linear, times, tables }))
    }
}

pub fn serve() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut out = io::BufWriter::new(io::stdout().lock());
    // Exercise the real pipe and the real shader in headless screenshot
    // tests. Never treat a software adapter as acceleration in the UI.
    let test =
        std::env::var_os("MIMIZAN_SCREENSHOT").is_some() && std::env::var_os("MIMIZAN_TEST_CARD").is_some();
    let ready = Card::open(test).and_then(|mut card| {
        super::self_test(&mut card)?;
        Ok(card)
    });
    let message = match &ready {
        Ok(card) => card.name.clone(),
        Err(e) => format!("!{e}"),
    };
    out.write_all(&(message.len() as u32).to_le_bytes())?;
    out.write_all(message.as_bytes())?;
    out.flush()?;
    let mut card = ready?;
    while let Some(frame) = Frame::read(&mut input)? {
        out.write_all(&card.run(&frame)?)?;
        out.flush()?;
    }
    Ok(())
}

pub(super) struct Helper {
    child: Option<Child>,
    tx: Sender<Frame>,
    rx: Receiver<Vec<u8>>,
    pub name: String,
}

impl Helper {
    pub fn start() -> Result<Self> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(ARG)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut output = child.stdout.take().context("no GPU output")?;
        let mut input = child.stdin.take().context("no GPU input")?;
        let (tx, frames) = channel::<Frame>();
        let (reply, rx) = channel();
        let mut helper = Self { child: Some(child), tx, rx, name: String::new() };
        // Include both blocking pipe directions in the deadline. One frame
        // at a time, so a driver stall cannot queue photographs in memory.
        std::thread::Builder::new().name("preview-pipe".into()).spawn(move || -> Result<()> {
            let mut length = [0; 4];
            output.read_exact(&mut length)?;
            let n = u32::from_le_bytes(length) as usize;
            ensure!((1..=4096).contains(&n));
            reply.send(read_vec(&mut output, n)?)?;
            for frame in frames {
                frame.write(&mut input)?;
                reply.send(read_vec(&mut output, frame.params.bytes())?)?;
            }
            Ok(())
        })?;
        let hello =
            helper.rx.recv_timeout(Duration::from_secs(10)).context("GPU start failed or timed out")?;
        helper.name = String::from_utf8(hello)?;
        if let Some(error) = helper.name.strip_prefix('!') {
            anyhow::bail!("{error}");
        }
        Ok(helper)
    }

    pub fn render(&self, frame: Frame) -> Result<Vec<u8>> {
        self.tx.send(frame).map_err(|_| anyhow::anyhow!("GPU worker stopped"))?;
        self.rx.recv_timeout(Duration::from_secs(4)).context("GPU stopped or timed out")
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        // The driver can be stuck even during device teardown. Reap our
        // private helper off the preview thread in that case too.
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = std::thread::Builder::new().name("preview-reaper".into()).spawn(move || child.wait());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reject_bad_geometry_before_allocating_or_dispatching() {
        for p in [
            Params::default(),
            Params { width: u32::MAX, height: u32::MAX, ..Default::default() },
            Params { x: u32::MAX, w: 1, h: 1, width: 1, height: 1, ..Default::default() },
        ] {
            assert!(Frame::read(&mut bytemuck::bytes_of(&p)).is_err());
        }
    }
}
