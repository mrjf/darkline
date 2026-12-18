//! Wet ink on the signature pad. Deposit a continuous line of liquid, then light the *combined*
//! surface once so crossings, dots and slow turns form pools without seams.

use crate::variation::{mix, noise};
use reader_signature_plugin::{Handwriting, Patch};
type Result<T> = std::result::Result<T, String>;

mod flow;
mod motion;
mod shader;

use flow::Feed;
use motion::Fleck;

// All lengths in pad points. The kernel extends past the visible rim of the ink.
const WIDTH: f32 = 10.0;
const RIM: f32 = 0.22;

/// Sample and release times in seconds on the same clock as the preview.
/// An absent frame requests the final, settled ink for a stamp or swatch.
pub struct Frame<'a> {
    pub now: f64,
    pub times: &'a [Vec<f64>],
    pub drawing: bool,
}

// Run the same deposition and drainage pass before playback. A long drip or
// a wide flick needs to fit the recording pad too. No pixel shading is needed.
pub(super) fn fits_pad(hand: &Handwriting) -> bool {
    let frame = Frame { now: f64::INFINITY, times: &hand.times, drawing: false };
    let Ok((drops, _)) = deposit(&hand.lines, Some(frame)) else { return false };
    let (lo, hi) = bounds(&drops);
    lo[0] >= 2.0 && lo[1] >= 3.0 && hi[0] <= 446.0 && hi[1] <= 158.0
}

fn deposit(strokes: &[Vec<[f32; 2]>], frame: Option<Frame<'_>>) -> Result<(Vec<Drop>, bool)> {
    // Limit total travel as well as the image. Even a small patch can be retraced many
    // times, or given an absurdly long segment on the command line.
    let mut length = 0.0;
    let mut ink = Ink::default();
    if let Some(p) = strokes.iter().flatten().next() {
        // The first touch is fixed for this signature, including during a pen lift.
        let t = frame.as_ref().and_then(|f| f.times.first()?.first()).copied().unwrap_or_default().to_bits();
        ink.seed = mix(p[0].to_bits() ^ p[1].to_bits().rotate_left(13) ^ t as u32 ^ (t >> 32) as u32);
    }
    for (index, stroke) in strokes.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
        for (i, p) in stroke.iter().enumerate() {
            if p.iter().any(|v| !v.is_finite() || v.abs() > 1e6) {
                return Err("signature point out of range".into());
            }
            length += if i == 0 { WIDTH } else { distance(stroke[i - 1], *p).max(1.0) };
            if length > 32_768.0 {
                return Err("liquid signature too long".into());
            }
        }
        let finished = index + 1 < strokes.len() || frame.as_ref().is_none_or(|f| !f.drawing);
        let times = frame.as_ref().and_then(|f| f.times.get(index)).map_or(&[][..], Vec::as_slice);
        let now = frame.as_ref().map_or(f64::INFINITY, |f| f.now);
        ink.deposit(stroke, finished, times, now);
    }
    let (drops, moving) = ink.settle();
    if drops.is_empty() {
        return Err("nothing was drawn".into());
    }
    Ok((drops, moving))
}

fn bounds(drops: &[Drop]) -> ([f32; 2], [f32; 2]) {
    // Include the entire spray, a pixel for the normal and two points for the shadow.
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for drop in drops {
        for j in 0..2 {
            min[j] = min[j].min(drop.center[j] - drop.radius);
            max[j] = max[j].max(drop.center[j] + drop.radius);
        }
    }
    (min, max)
}

/// Draw the same relief at preview or print resolution, with no PDF or PNG round trip.
pub fn render(strokes: &[Vec<[f32; 2]>], color: [f32; 3], scale: f32, frame: Option<Frame<'_>>) -> Result<Patch> {
    let (drops, moving) = deposit(strokes, frame)?;
    let (min, max) = bounds(&drops);
    let origin = min.map(|v| v.floor() - 2.0);
    let [w, h] = [0, 1].map(|j| ((max[j].ceil() + 2.0 - origin[j]) * scale).ceil() as usize);
    if !(1.0..=4.0).contains(&scale) || w > 4096 || h > 4096 || w * h > 4_194_304 {
        return Err("liquid signature too large".into());
    }
    let mut field = Field { w, h, scale, origin, density: vec![0.0; w * h] };
    for drop in drops {
        field.drop_at(drop.center, drop.radius, drop.mass);
    }
    Ok(Patch { origin, width: w as u32, height: h as u32, rgba: field.light(color), moving })
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

struct Drop {
    center: [f32; 2],
    radius: f32,
    mass: f32,
}

#[derive(Default)]
struct Ink {
    seed: u32,
    line: Vec<Drop>,
    feed: Vec<Feed>,
    filling: bool,
    flecks: Vec<Fleck>,
}

impl Ink {
    // Quadratic arcs through the midpoints smooth the hand. Each arc receives
    // half the delivery time of each adjacent segment. Pen speed stretches
    // the strand, and the pressure field integrates the supply across strokes.
    fn deposit(&mut self, points: &[[f32; 2]], finished: bool, times: &[f64], now: f64) {
        let age = |i| times.get(i).or_else(|| times.last()).map_or(f32::INFINITY, |t| (now - t) as f32);
        let first = points[0];
        self.line.push(Drop { center: first, radius: 10.6, mass: 1.14 });
        let nib = mix(self.seed ^ first[0].to_bits().rotate_left(8) ^ first[1].to_bits());
        let mut seed = nib;
        let mut prev = first;
        let mut flow = 1.0_f32;
        let mut travel = 0.0;
        let mut flick = 43.0 + (seed % 31) as f32;
        let mut dir = [1.0, 0.0];
        let mut previous_time = 0.0;
        for (i, &p) in points.iter().enumerate() {
            // The final half-arc is provisional: its control points change on the next move.
            // Only settled arcs can fling specks from a known tangent.
            let settled = finished || i + 1 < points.len();
            let a = points[i.saturating_sub(1)];
            let b = points[(i + 1).min(points.len() - 1)];
            let next = distance(p, b);
            let span = (distance(a, p) + next) * 0.5;
            let steps = (span / 1.5).ceil() as usize;
            // A stationary pointer produces no moves. Charge the elapsed time to
            // its last position, including the interval before the button came up.
            let end = if settled { times.get(i + 1).copied() } else { Some(now) };
            let elapsed = times.get(i).zip(end).map_or(next / 450.0, |(start, end)| ((end - start) as f32).max(0.0));
            let transit = if next > 0.0 { elapsed.min(0.045 + next / 450.0) } else { 0.0 };
            let hold = elapsed - transit;
            let arc_time = 0.5 * (previous_time + transit);
            let end_age = if next > 0.0 { age(i + 1) + 0.5 * transit } else { age(i) };
            previous_time = transit;
            for j in 1..=steps {
                let t = j as f32 / steps as f32;
                let q = [0, 1].map(|k| p[k] + 0.5 * ((a[k] - p[k]) * (1.0 - t).powi(2) + (b[k] - p[k]) * t * t));
                let ds = distance(prev, q);
                if ds < 0.001 {
                    continue;
                }
                dir = [0, 1].map(|k| (q[k] - prev[k]) / ds);
                travel += ds;
                let dt = arc_time / steps as f32;
                let speed = if arc_time > 0.0 { span / arc_time } else { 1250.0 };
                let target = 1.12 + 0.35 * dir[1] - 0.40 * (speed / 1250.0).min(1.0);
                flow += (target - flow) * (ds / 7.0).min(1.0);
                let pressure = noise(nib, travel / 31.0);
                let ripple = 0.115 * pressure + 0.052 * noise(nib ^ 3, travel / 7.0);
                let radius = WIDTH * 0.80 * (flow + ripple).max(0.38);
                // Integral of (1 - x²)³ across a diameter is 32/35 times the radius.
                let mass = ds * (35.0 / 32.0) / radius * flow.sqrt();
                let center = [0, 1].map(|k| (prev[k] + q[k]) * 0.5);
                self.line.push(Drop { center, radius, mass });
                self.feed.push(Feed::new(center, ds * (1.0 + 0.14 * pressure), dt, end_age + (1.0 - t) * arc_time));
                if settled && travel > flick && (flow < 0.91 || travel > flick + 30.0) {
                    self.spray(q, dir, &mut seed, age(i + 1), Some((speed / 620.0).clamp(0.38, 1.32)));
                    flick = travel + 77.0 + (seed % 85) as f32;
                }
                prev = q;
            }
            // After a second the nib is in a saturated pool. Further contact
            // can neither expand it nor lengthen the stream below it.
            if !settled && hold < 1.0 {
                self.filling = true;
            }
            if hold > 0.0 {
                let duration = hold.min(1.0);
                let radius = (80.0 + 280.0 * duration).sqrt();
                self.line.push(Drop { center: p, radius, mass: (duration * 14.0).min(1.1) });
                self.feed.push(Feed::new(p, 0.0, duration, age(i) - duration));
            }
        }
        if points.len() > 1 {
            self.line.push(Drop { center: prev, radius: 8.0 * flow, mass: 0.92 });
        }
        if finished && travel > 35.0 {
            self.spray(prev, dir, &mut seed, age(points.len()), None);
        }
    }
}

struct Field {
    w: usize,
    h: usize,
    scale: f32,
    origin: [f32; 2],
    density: Vec<f32>,
}

impl Field {
    fn drop_at(&mut self, p: [f32; 2], radius: f32, mass: f32) {
        let [cx, cy] = [0, 1].map(|k| (p[k] - self.origin[k]) * self.scale - 0.5);
        let r = radius * self.scale;
        let inv = 1.0 / (r * r);
        let x0 = (cx - r) as usize;
        let x1 = ((cx + r).ceil() as usize).min(self.w);
        for y in (cy - r) as usize..((cy + r).ceil() as usize).min(self.h) {
            let row = &mut self.density[y * self.w..][x0..x1];
            let v = 1.0 - (y as f32 - cy).powi(2) * inv;
            for (i, d) in row.iter_mut().enumerate() {
                let k = (v - ((x0 + i) as f32 - cx).powi(2) * inv).max(0.0);
                *d += mass * k * k * k;
            }
        }
    }

    fn light(&self, color: [f32; 3]) -> Vec<u8> {
        let mut rgba = vec![0; self.w * self.h * 4];
        let d = &self.density;
        let offset = (0.9 * self.scale).round() as usize * self.w + (0.4 * self.scale).round() as usize;
        for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let f = d[i];
            let shadow = d[i.saturating_sub(offset)];
            if f == 0.0 && shadow == 0.0 {
                continue;
            }
            // A short, soft shadow under the lower edge, including the contact line.
            let shade = (shadow * 0.32 + f * 0.23).min(0.16);
            let coverage = ((f - RIM) * (5.0 * self.scale) + 0.5).clamp(0.0, 1.0);
            let alpha = coverage + shade * (1.0 - coverage);
            pixel[3] = (alpha * 255.0 + 0.5) as u8;
            if coverage == 0.0 {
                continue;
            }
            // Surface height saturates in pools. Differentiate it for the normal. The margin
            // extends past every kernel, so all four neighbours exist wherever there is ink.
            let z = (f - RIM).max(0.0);
            let depth = (z / (z + 0.55)).sqrt();
            let slope = -0.5 * self.scale * 4.2 * 0.275 / (depth.max(0.22) * (z + 0.55).powi(2));
            let nx = (d[i + 1] - d[i - 1]) * slope;
            let ny = (d[i + self.w] - d[i - self.w]) * slope;
            let nz = (1.0 + nx * nx + ny * ny).sqrt().recip();
            // Anchor reflections to the pad even as drawing to the left moves the crop.
            let xy = [i % self.w, i / self.w];
            let pos = [0, 1].map(|k| (self.origin[k] + (xy[k] as f32 + 0.5) / self.scale) / WIDTH);
            let rgb = shader::shade(color, [nx * nz, ny * nz, nz], depth, pos, self.scale);
            for k in 0..3 {
                pixel[k] = (rgb[k] as f32 * coverage / alpha) as u8;
            }
        }
        rgba
    }
}
