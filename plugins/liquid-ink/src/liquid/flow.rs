//! Local fluid balance in pad points. Integrate delivery over the pen contact
//! patch. Once weight exceeds capillary retention, the excess can drain.

use super::{Drop, distance};
use crate::variation::{Random, mix, noise};

// Pressure is sampled more finely than the nib width, independently of render scale.
const STEP: f32 = 3.0;
const CONTACT: f32 = 12.0;
const CAPACITY: f32 = 20.4;

pub(super) struct Feed {
    at: [f32; 2],
    volume: f32,
    duration: f32,
    age: f32,
}

impl Feed {
    pub fn new(at: [f32; 2], travel: f32, duration: f32, age: f32) -> Self {
        // A film carried by the moving nib and a continuous supply even at rest.
        let volume = 0.63 * travel + 165.0 * duration;
        Self { at, volume, duration, age }
    }
}

#[derive(Default, Clone)]
struct Pool {
    capacity: f32,
    volume: f32,
    moment: [f32; 2],
    outlet: Option<usize>,
}

pub(super) struct Drip {
    seed: u32,
    start: [f32; 2],
    excess: f32,
    age: f32,
}

// Integrate in writing order. Each overlapping contact patch receives the
// sum of all passes, including earlier strokes. Once the first cell spills,
// its neighbours feed that outlet rather than seeding a row of new drips.
pub(super) fn drain(feed: &[Feed], seed: u32) -> Vec<Drip> {
    let Some(first) = feed.first() else { return Vec::new() };
    let [x0, y0] = first.at;
    let mut lo = first.at;
    let mut hi = lo;
    for sample in feed {
        for k in 0..2 {
            lo[k] = lo[k].min(sample.at[k]);
            hi[k] = hi[k].max(sample.at[k]);
        }
    }
    let left = ((lo[0] - x0) / STEP).floor() as i32 - 4;
    let top = ((lo[1] - y0) / STEP).floor() as i32 - 4;
    let width = (((hi[0] - x0) / STEP).floor() as i32 + 5 - left) as usize;
    let height = (((hi[1] - y0) / STEP).floor() as i32 + 5 - top) as usize;
    // Larger crops will be rejected by the renderer, before any pixel allocation.
    if width > 1380 || height > 1380 || width * height > 520_000 {
        return Vec::new();
    }
    let mut pools = vec![Pool::default(); width * height];
    let mut drips: Vec<Drip> = Vec::new();
    for sample in feed {
        let [x, y] = sample.at;
        let i = ((x - x0) / STEP).floor() as i32;
        let j = ((y - y0) / STEP).floor() as i32;
        for row in j - 3..=j + 4 {
            let dy = row as f32 * STEP + y0 - y;
            for col in i - 3..=i + 4 {
                let dx = col as f32 * STEP + x0 - x;
                let h = 1.0 - (dx * dx + dy * dy) / (CONTACT * CONTACT);
                if h <= 0.0 {
                    continue;
                }
                let dm = h * h * sample.volume;
                let pool = &mut pools[(row - top) as usize * width + (col - left) as usize];
                if pool.capacity == 0.0 {
                    // Surface energy varies smoothly across the paper. All later
                    // passes over this cell encounter the same retention threshold.
                    let grain = noise(seed, col as f32 / 5.0) + noise(seed ^ 11, row as f32 / 4.0);
                    pool.capacity = CAPACITY * (1.0 + 0.16 * grain);
                }
                pool.volume += dm;
                let extra = pool.volume - pool.capacity;
                let outlet = if let Some(index) = pool.outlet {
                    index
                } else {
                    // Freeze the centre of pressure at the instant of release.
                    let retained = dm - extra.max(0.0);
                    pool.moment[0] += retained * x;
                    pool.moment[1] += retained * y;
                    if extra <= 0.0 {
                        continue;
                    }
                    let start = pool.moment.map(|m| m / pool.capacity);
                    // Several cells may spill in the same long hold. Interpolate
                    // their onset and keep the earliest, independent of frame rate.
                    let age = sample.age + sample.duration * (extra / dm).min(1.0);
                    let index = drips
                        .iter()
                        .position(|d| distance(d.start, start) < 1.9 * CONTACT)
                        .unwrap_or_else(|| {
                            // The pool expands into new cells during a hold. Key its
                            // properties to the outlet, never the current footprint.
                            let seed = mix(seed.wrapping_add(drips.len() as u32));
                            drips.push(Drip { seed, start, excess: 0.0, age });
                            drips.len() - 1
                        });
                    drips[index].age = drips[index].age.max(age);
                    pool.outlet = Some(index);
                    index
                };
                // Adjacent kernels measure the same ink. Take the peak, not the sum.
                drips[outlet].excess = drips[outlet].excess.max(extra);
            }
        }
    }
    drips
}

impl Drip {
    pub(super) fn pour(&self, drops: &mut Vec<Drop>) -> bool {
        let [x, source] = self.start;
        let mut rng = Random(self.seed);
        let load = self.excess / (self.excess + 5.0);
        // More volume can draw a longer filament. A wider one uses more
        // liquid per unit of travel. Drag and wetting vary between outlets.
        let girth = 0.78 + 0.53 * rng.unit();
        let viscosity = 0.66 + 0.93 * rng.unit();
        let volume = load.powf(0.9) / girth.powf(1.7);
        let reach = 39.0 * (1.08 * volume).tanh();
        // Find the downward-facing edge of the pool and the first separate
        // line below it. A crossing can hold ink, and a later stroke can
        // catch a growing thread. Never draw through either contact line.
        let mut spans = Vec::new();
        for d in drops.iter() {
            let radius = d.radius * 0.61;
            let dx = d.center[0] - x;
            if dx.abs() >= radius || d.center[1] < source - radius {
                continue;
            }
            let half = (radius * radius - dx * dx).sqrt();
            spans.push((d.center[1] - half, d.center[1] + half));
        }
        spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut base = source;
        let mut hit = f32::INFINITY;
        for (top, bottom) in spans {
            if top > base + 0.5 {
                hit = top;
                break;
            }
            base = base.max(bottom);
        }
        // Ink already running down a vertical stroke stays in that stroke.
        if base <= source || base - source > CONTACT * 1.4 {
            return false;
        }
        let y = base - 3.0;
        // When the nascent bulb touches a sloping strand, capillary
        // attraction keeps it on that strand rather than starting a spur.
        let wick = drops.iter().any(|d| {
            let dx = d.center[0] - x;
            let dy = d.center[1] - base;
            let r = 0.61 * d.radius;
            (dx.abs() - 3.7).max(0.0).powi(2) + (dy - 5.0).powi(2) < r * r
        });
        if wick {
            return false;
        }
        // Leave a slight wandering trail where one side of the contact line
        // pinned first. The neck follows the track already laid by the bead.
        let slope = rng.signed() * 0.085;
        let at = |depth: f32| {
            let wall = noise(self.seed ^ 37, depth / 11.0);
            x + (slope * depth + 0.82 * wall) * (depth / 8.0).min(1.0)
        };
        // A leaning thread can touch a line that misses the vertical centre.
        for d in drops.iter() {
            let depth = d.center[1] - y;
            if depth <= 8.0 || depth > reach + d.radius + 5.0 {
                continue;
            }
            let dx = d.center[0] - at(depth);
            let r = d.radius * 0.61;
            if dx.abs() < r + 1.1 * girth {
                hit = hit.min(d.center[1] - (r * r - dx * dx).max(0.0).sqrt());
            }
        }
        let caught = hit < y + reach + 4.3;
        let target = if caught { (hit + 0.9 - y).min(reach + 1.0) } else { reach };
        if target <= 0.0 {
            return false;
        }

        // Accumulation precedes motion. A heavy pool overcomes surface tension sooner.
        let lag = (0.07 + 0.44 * rng.unit().powi(2)) * viscosity / (0.8 + load);
        let release = (self.age / lag).clamp(0.0, 1.0);
        let mut time = (self.age - lag).max(0.0);
        let mut length = 0.0_f32;
        let mut speed = 0.0_f32;
        let pin = 3.0 + rng.unit() * 16.0;
        let width = 1.2 + 2.3 * rng.unit();
        let grip = 0.6 + 6.0 * rng.unit().powi(2);
        // Fixed-time integration of gravity against a viscous thread. Local
        // pinning slows the contact line. After release the bead accelerates
        // again, then settles as it runs out of ink. Replay from the event
        // time, so skipped frames and export do not change the trail.
        if time >= 10.0 {
            length = target;
        }
        while time > 0.0 && length < target {
            let dt = time.min(1.0 / 120.0);
            let stick = 1.0 / (1.0 + ((length - pin) / width).powi(4));
            let resistance = viscosity * (6.4 + 0.065 * length) * (1.0 + grip * stick);
            let supply = if caught { 1.0 } else { ((target - length) / 4.5).min(1.0).sqrt() };
            let acceleration = (170.0 + 270.0 * load) * supply;
            speed = (speed + dt * acceleration) / (1.0 + dt * resistance);
            length = (length + speed * dt).min(target);
            time -= dt;
        }
        let moving = length < target;
        let progress = (length / target).sqrt();
        // A convex apron at the lip narrows into a strand. The leading mass
        // pulls the strand thinner as it stretches, thickening again at the tip.
        let bulb = (3.8 + 4.4 * load) * girth * (0.79 + 0.49 * rng.unit());
        let bead = if caught { ((target - length) / bulb).min(1.0) } else { 1.0 };
        let neck = (2.58 + 1.45 * load) * girth * (0.86 + 0.39 * rng.unit());
        let apron = 8.2 + 5.6 * load + 3.9 * rng.unit();
        for i in 0..length.ceil() as usize {
            let depth = i as f32 + 0.5;
            let top = (1.0 - depth / apron).max(0.0);
            let bottom = (1.0 - (length - depth) / (bulb * 1.45)).clamp(0.0, 1.0);
            let ripple = 0.15 * noise(self.seed ^ 73, depth * 0.14);
            let waist = neck * (1.0 + ripple - 0.21 * progress);
            let radius = waist + (11.2 - waist) * top.powi(3)
                + (bulb - waist) * bottom.powi(2) * bead;
            drops.push(Drop {
                center: [at(depth), y + depth],
                radius,
                mass: 1.06 / radius * (length - i as f32).min(1.0),
            });
        }
        if bead > 0.0 {
            let radius = bulb * (0.72 + 0.28 * progress);
            let tension = (speed / 65.0).min(1.0) * ((target - length) / 4.0).min(1.0);
            let stretch = (0.26 + 0.23 * rng.unit() + 0.26 * tension) * progress;
            let center = [at(length), y + length];
            drops.push(Drop { center, radius, mass: 1.09 * bead * release });
            drops.push(Drop {
                center: [center[0], center[1] - radius * stretch],
                radius: radius * 0.88,
                mass: 0.65 * bead * progress,
            });
        }
        moving
    }
}
