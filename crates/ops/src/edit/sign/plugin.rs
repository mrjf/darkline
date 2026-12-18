//! One optional brush shared by the pad and CLI. Only a native host launches a
//! helper, on demand. The browser links the same implementation into its module.

use super::{Signature, rgba_signature};
use crate::util::invalid;
use reader_core::Result;
pub use reader_signature_plugin::{Brush, Handwriting, Patch, Request};
use reader_signature_plugin::VERSION;

pub struct Plugin {
    pub brush: Brush,
    backend: Backend,
}

enum Backend {
    #[cfg(not(target_arch = "wasm32"))]
    Process(native::Worker),
    Linked {
        describe: fn() -> Brush,
        render: fn(&Request) -> std::result::Result<Patch, String>,
    },
}

impl Plugin {
    pub fn open() -> Result<Option<Self>> {
        #[cfg(target_arch = "wasm32")]
        { Ok(None) }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = native::path()? else { return Ok(None) };
            let (worker, brush) = native::Worker::start(path).map_err(|e| invalid(format!("signature plugin: {e}")))?;
            Self::new(brush, Backend::Process(worker)).map(Some)
        }
    }

    /// Use the same protocol on targets that cannot launch a helper process.
    pub fn linked(describe: fn() -> Brush, render: fn(&Request) -> std::result::Result<Patch, String>) -> Result<Self> {
        Self::new(describe(), Backend::Linked { describe, render })
    }

    fn new(brush: Brush, backend: Backend) -> Result<Self> {
        let b = &brush;
        if b.schema != VERSION || b.name.is_empty() || b.name.len() > 64 || !(1..=6).contains(&b.colors.len())
            || b.colors.iter().any(|(name, _)| name.is_empty() || name.len() > 64)
        {
            return Err(invalid("incompatible signature plugin"));
        }
        Self::validate(b.demo.as_ref())?;
        Ok(Self { brush, backend })
    }

    pub fn demo(&self) -> Result<Option<Handwriting>> {
        if !self.brush.resample {
            return Ok(self.brush.demo.clone());
        }
        let hand = match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::Process(worker) => worker.demo().map_err(|e| invalid(format!("signature demo: {e}")))?,
            Backend::Linked { describe, .. } => describe().demo,
        };
        Self::validate(hand.as_ref())?;
        Ok(hand)
    }

    fn validate(hand: Option<&Handwriting>) -> Result<()> {
        if let Some(demo) = hand {
            let mut last = 0.0;
            if demo.lines.is_empty() || demo.lines.len() != demo.times.len() {
                return Err(invalid("invalid signature demo"));
            }
            for (line, times) in demo.lines.iter().zip(&demo.times) {
                if line.is_empty() || line.len() != times.len()
                    || times.iter().any(|&t| {
                        let invalid = !(last..=120.0).contains(&t);
                        last = t;
                        invalid
                    })
                {
                    return Err(invalid("invalid signature timing"));
                }
            }
        }
        Ok(())
    }

    pub fn color(&self, index: usize) -> [f32; 3] {
        self.brush.colors[index].1.map(|v| v as f32 / 255.0)
    }

    pub fn render(&self, strokes: &[Vec<[f32; 2]>], times: &[Vec<f64>], now: Option<f64>, drawing: bool, color: [f32; 3], scale: f32) -> Result<Patch> {
        let request = Request { strokes: strokes.to_vec(), times: times.to_vec(), now, drawing, color, scale };
        let patch = match &self.backend {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::Process(worker) => worker.render(request).map_err(|e| invalid(format!("signature plugin: {e}")))?,
            Backend::Linked { render, .. } => render(&request).map_err(invalid)?,
        };
        if patch.size().ok() != Some(patch.rgba.len()) {
            return Err(invalid("invalid signature patch"));
        }
        Ok(patch)
    }

    // A saved signature is just a transparent image. Reading it never runs a plugin.
    pub fn signature(&self, strokes: &[Vec<[f32; 2]>], times: &[Vec<f64>], color: [f32; 3]) -> Result<Signature> {
        let patch = self.render(strokes, times, None, false, color, 4.0)?;
        rgba_signature(patch.width, patch.height, &patch.rgba, 0.25)
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use reader_signature_plugin::{Brush, Handwriting, Patch, Request, read, write};
    use std::io::{self, BufReader, BufWriter, Read, Write};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{self, SyncSender};
    use std::time::Duration;

    // Plugins are trusted local programs. Never search PATH, the working directory
    // or a document's folder. An empty override disables the bundled brush.
    pub fn path() -> reader_core::Result<Option<PathBuf>> {
        if let Some(value) = std::env::var_os("READER_SIGNATURE_PLUGIN") {
            if value.is_empty() {
                return Ok(None);
            }
            let path = PathBuf::from(value);
            if !path.is_absolute() {
                return Err(super::invalid("READER_SIGNATURE_PLUGIN needs an absolute path"));
            }
            return Ok(Some(path));
        }
        #[cfg(target_os = "macos")]
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
            && dir.ends_with("Contents/MacOS")
            && let Some(contents) = dir.parent()
        {
            let path = contents.join("PlugIns/Signature");
            if path.is_file() {
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    // One worker for the dialog's lifetime. Keep both directions of pipe I/O on
    // its thread so a broken helper cannot block the window indefinitely.
    enum Job {
        Render(Request, SyncSender<io::Result<Patch>>),
        Demo(SyncSender<io::Result<Option<Handwriting>>>),
    }
    pub struct Worker {
        child: std::sync::Mutex<Child>,
        tx: SyncSender<Job>,
    }

    impl Worker {
        pub fn start(path: PathBuf) -> io::Result<(Self, Brush)> {
            let mut cmd = Command::new(path);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            }
            let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
            let mut input = BufWriter::new(child.stdin.take().unwrap());
            let mut output = BufReader::new(child.stdout.take().unwrap());
            let (tx, jobs) = mpsc::sync_channel::<Job>(1);
            let (hello, info) = mpsc::sync_channel(1);
            let worker = Self { child: std::sync::Mutex::new(child), tx };
            std::thread::Builder::new().name("signature".into()).spawn(move || {
                if hello.send(read(&mut output, 1 << 20)).is_err() {
                    return;
                }
                for job in jobs {
                    let (req, reply) = match job {
                        Job::Render(req, reply) => (req, reply),
                        Job::Demo(reply) => {
                            let demo = (|| {
                                write(&mut input, &"demo")?;
                                input.flush()?;
                                read(&mut output, 1 << 20)
                            })();
                            if reply.send(demo).is_err() {
                                break;
                            }
                            continue;
                        }
                    };
                    let response = (|| {
                        write(&mut input, &req)?;
                        input.flush()?;
                        let result: Result<Patch, String> = read(&mut output, 4096)?;
                        let mut image = result.map_err(io::Error::other)?;
                        image.rgba = vec![0; image.size()?];
                        output.read_exact(&mut image.rgba)?;
                        Ok(image)
                    })();
                    if reply.send(response).is_err() {
                        break;
                    }
                }
            })?;
            let brush = worker.receive(info)?;
            Ok((worker, brush))
        }

        fn receive<T>(&self, rx: mpsc::Receiver<io::Result<T>>) -> io::Result<T> {
            rx.recv_timeout(Duration::from_millis(1500)).unwrap_or_else(|e| {
                let _ = self.child.lock().unwrap().kill();
                Err(io::Error::other(e))
            })
        }

        pub fn demo(&self) -> io::Result<Option<Handwriting>> {
            let (reply, rx) = mpsc::sync_channel(1);
            self.tx.try_send(Job::Demo(reply)).map_err(|_| io::Error::other("brush unavailable"))?;
            self.receive(rx)
        }

        pub fn render(&self, request: Request) -> io::Result<Patch> {
            let (reply, rx) = mpsc::sync_channel(1);
            self.tx.try_send(Job::Render(request, reply)).map_err(|_| io::Error::other("brush unavailable"))?;
            self.receive(rx)
        }
    }

    impl Drop for Worker {
        fn drop(&mut self) {
            let child = self.child.get_mut().unwrap();
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
