//! Centre lines of the Anomaly autograph. Each Bézier is one gesture, with its own
//! duration in milliseconds. The handles control how the hand speeds up and brakes.

use crate::variation::{Random, noise};
use kurbo::{BezPath, ParamCurve};
use reader_signature_plugin::Handwriting;

struct Stroke {
    lift_ms: u16,
    path: &'static str,
    ms: &'static [u16],
}

const PEN: [Stroke; 4] = [
    // Lean into the capital, hesitate at the point, then pull the downstroke.
    Stroke {
        lift_ms: 0,
        path: "M46 126 C41 119 66 85 75 72 C89 51 119 15 128 17
               C132 15 126 29 121 42 C113 63 99 98 103 106",
        ms: &[170, 136, 92, 110],
    },
    Stroke {
        lift_ms: 171,
        path: "M24 105 C32 105 66 84 88 79 Q100 76 115 78",
        ms: &[88, 32],
    },
    // The n runs into a pinched o. Climb more slowly into the first hump of the m.
    Stroke {
        lift_ms: 76,
        path: "M108 102 C112 93 134 60 143 58 C145 60 130 90 136 91
               C142 90 161 49 176 46
               C156 61 145 100 154 97 C169 95 195 57 187 51
               C182 47 176 52 170 60 C181 54 193 60 205 50
               C202 62 183 98 186 103
               C191 92 229 41 233 39 C233 46 212 81 214 85
               C217 82 237 51 249 54 C249 63 225 94 236 91
               C249 89 276 52 291 46",
        ms: &[108, 77, 95, 100, 142, 58, 77, 96, 142, 79, 84, 83, 72],
    },
    // Replant at the a. Roll through the l and y, then whip the pen off the paper.
    Stroke {
        lift_ms: 121,
        path: "M292 47 C286 37 249 84 252 90 C258 99 284 62 293 45
               C289 59 269 95 275 99
               C290 98 337 34 332 29 C327 22 310 63 306 73
               Q300 89 293 97 C301 95 338 65 347 49
               C347 56 329 82 337 83 C347 84 367 55 374 38
               C370 53 332 114 314 116 C307 118 318 108 336 96
               C361 76 395 57 410 44",
        ms: &[146, 113, 95, 138, 102, 47, 102, 76, 104, 161, 105, 76],
    },
];

/// Give each replay its own slant, rhythm, pauses and imperfections. Only the
/// sampled points and times go to the renderer, exactly as for a real pen.
pub fn handwriting() -> Handwriting {
    let seed = getrandom::u32().unwrap_or(0x7351_9ab4);
    // Oversized takes are rare. Bound the work even if every candidate
    // happens to have one stray speck outside the pad.
    let mut rng = Random(seed);
    for _ in 0..8 {
        let hand = take(rng.0);
        if super::liquid::fits_pad(&hand) {
            return hand;
        }
        rng.unit();
    }
    take(rng.0)
}

fn take(seed: u32) -> Handwriting {
    let mut rng = Random(seed);
    let slant = 0.098 * rng.signed();
    let baseline = 0.018 * rng.signed();
    let tempo = 1.0 + 0.16 * rng.signed();
    let mut lines = Vec::new();
    let mut times = Vec::new();
    let mut clock = 0.0;
    let mut travel = 0.0_f32;
    for stroke in PEN {
        clock += f64::from(stroke.lift_ms as f32 * (1.0 + 0.4 * rng.signed())) * 0.001;
        let mut line = Vec::new();
        let mut time = Vec::new();
        let path = BezPath::from_svg(stroke.path).expect("signature demo path");
        debug_assert_eq!(path.segments().count(), stroke.ms.len());
        let shift = [1.5 * rng.signed(), 2.0 * rng.signed()];
        let mut pace = rng.signed();
        for (curve, &ms) in path.segments().zip(stroke.ms) {
            // A run of connected letters shares momentum. A short hesitation
            // near a reversal deposits extra liquid while the tip is moving slowly.
            pace = 0.41 * pace + 0.59 * rng.signed();
            let duration = ms as f32 * tempo * (1.0 + 0.35 * pace);
            let n = (duration / 4.8).ceil() as usize;
            let hesitate = 0.071 * rng.unit().powi(7);
            let push = 0.28 * rng.signed();
            let mut last = curve.eval(0.0);
            for i in usize::from(!line.is_empty())..=n {
                let t = i as f32 / n as f32;
                let p = curve.eval(f64::from(t));
                travel += p.distance(last) as f32;
                last = p;
                let x = p.x as f32;
                let y = p.y as f32;
                let dx = 2.4 * noise(seed, travel / 46.0) + 0.48 * noise(seed ^ 1, travel / 12.5);
                let dy = 2.8 * noise(seed ^ 2, travel / 42.0) + 0.63 * noise(seed ^ 3, travel / 13.0);
                line.push([x + slant * (80.0 - y) + shift[0] + dx,
                           y + baseline * (x - 218.0) + shift[1] + dy]);
                let elapsed = duration * 0.001 * (t + push * t * (1.0 - t)) + hesitate * t.powi(5);
                time.push(clock + f64::from(elapsed));
            }
            clock = *time.last().unwrap();
        }
        lines.push(line);
        times.push(time);
    }
    Handwriting { lines, times }
}
