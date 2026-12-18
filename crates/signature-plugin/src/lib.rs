//! One signature brush per process. Start with a versioned description, then exchange
//! one request and one patch at a time. JSON headers are a single line, followed by
//! exactly width * height * 4 bytes of straight-alpha sRGB for a successful patch.
//! Neither the PDF nor the signature library crosses this boundary.

use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Read, Write};

pub const VERSION: &str = "reader.signature/1";

#[derive(Clone, Serialize, Deserialize)]
pub struct Handwriting {
    pub lines: Vec<Vec<[f32; 2]>>,
    pub times: Vec<Vec<f64>>,
}

#[derive(Serialize, Deserialize)]
pub struct Brush {
    pub schema: String,
    pub name: String,
    pub colors: Vec<(String, [u8; 3])>,
    pub demo: Option<Handwriting>,
    /// Accept a "demo" message to generate a fresh path on each replay.
    #[serde(default)]
    pub resample: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Request {
    pub strokes: Vec<Vec<[f32; 2]>>,
    pub times: Vec<Vec<f64>>,
    /// Seconds on the pen clock. None asks for the fully settled result.
    pub now: Option<f64>,
    pub drawing: bool,
    pub color: [f32; 3],
    pub scale: f32,
}

#[derive(Serialize, Deserialize)]
pub struct Patch {
    pub origin: [f32; 2],
    pub width: u32,
    pub height: u32,
    pub moving: bool,
    #[serde(skip)]
    pub rgba: Vec<u8>,
}

impl Patch {
    pub fn size(&self) -> io::Result<usize> {
        let pixels = u64::from(self.width) * u64::from(self.height);
        if !(1..=4_194_304).contains(&pixels) || self.width > 4096 || self.height > 4096
            || self.origin.iter().any(|x| !x.is_finite() || x.abs() > 1.1e6)
        {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid signature patch"));
        }
        Ok(pixels as usize * 4)
    }
}

pub fn read<T: serde::de::DeserializeOwned>(r: &mut impl BufRead, limit: u64) -> io::Result<T> {
    let mut buf = Vec::new();
    r.take(limit).read_until(b'\n', &mut buf)?;
    if !buf.ends_with(b"\n") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "missing or oversized brush message"));
    }
    Ok(serde_json::from_slice(&buf)?)
}

pub fn write(w: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    serde_json::to_writer(&mut *w, value)?;
    w.write_all(b"\n")
}

pub fn serve(describe: fn() -> Brush, render: fn(&Request) -> Result<Patch, String>) -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::BufWriter::new(io::stdout().lock());
    write(&mut output, &describe())?;
    output.flush()?;
    while let Some(&first) = input.fill_buf()?.first() {
        // Commands are strings. Frames keep their original object format.
        if first == b'"' {
            if read::<String>(&mut input, 64)? != "demo" {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "unknown brush command"));
            }
            write(&mut output, &describe().demo)?;
            output.flush()?;
            continue;
        }
        let request = read(&mut input, 4 << 20)?;
        let reply = render(&request);
        write(&mut output, &reply)?;
        if let Ok(patch) = reply {
            if patch.size()? != patch.rgba.len() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid pixel count"));
            }
            output.write_all(&patch.rgba)?;
        }
        output.flush()?;
    }
    Ok(())
}
