//! Liquid ink for the signature pad. The demo is just another timed pen path.

mod demo;
mod liquid;
mod variation;

use reader_signature_plugin::{Brush, Patch, Request, VERSION};

pub fn brush() -> Brush {
    Brush {
        schema: VERSION.into(),
        name: "Liquid ink".into(),
        colors: vec![
            ("Blood".into(), [0xed, 0x0a, 0x17]),
            ("Zombie Blood".into(), [0x79, 0xff, 0x00]),
            ("Blue".into(), [0x16, 0x68, 0xfb]),
            ("Purple".into(), [0x98, 0x33, 0xf6]),
            ("Yellow".into(), [0xff, 0xc2, 0x09]),
            ("Black".into(), [0x21, 0x22, 0x2c]),
        ],
        demo: Some(demo::handwriting()),
        resample: true,
    }
}

pub fn render(request: &Request) -> Result<Patch, String> {
    let frame = (!request.times.is_empty()).then_some(liquid::Frame {
        now: request.now.unwrap_or(f64::INFINITY),
        times: &request.times,
        drawing: request.drawing,
    });
    liquid::render(&request.strokes, request.color, request.scale, frame)
}
