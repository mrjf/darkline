//! Pad-space ink in motion. The age of each event comes from the pen sample that
//! released the liquid. Positions are evaluated directly, even after a skipped frame.

use super::{Drop, Ink, distance};

pub(super) struct Fleck {
    from: [f32; 2],
    landing: [f32; 2],
    radius: f32,
    stretch: f32,
    flight: f32,
    age: f32,
}

impl Ink {
    // A change of colour, resolution or crop must never move a speck of ink.
    // The heavier drops stay near the pen, fine satellites fan out ahead of it.
    pub(super) fn spray(&mut self, p: [f32; 2], dir: [f32; 2], seed: &mut u32, age: f32, speed: Option<f32>) {
        let mut rand = || {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (*seed >> 8) as f32 / 16777216.0
        };
        let side = if rand() < 0.5 { -1.0 } else { 1.0 };
        let angle = side * (0.62 + 1.7 * rand());
        let strength = speed.map_or(1.0, |_| 0.72 + 0.40 * rand());
        let count = (strength * (9.0 + 14.0 * rand())) as usize;
        let reach = (11.0 + 11.0 * rand()) * speed.unwrap_or(1.0).sqrt();
        for i in 0..count {
            let large = i == 0;
            let spread = if large { 0.0 } else { rand() - rand() };
            let (sin, cos) = (angle + spread * 1.4).sin_cos();
            let r = if large { reach } else { 9.0 + (reach + 8.0) * rand().powi(2) };
            let dx = r * (cos * dir[0] - sin * dir[1]);
            let dy = r * (cos * dir[1] + sin * dir[0]);
            let size = if large { 3.0 + 2.8 * rand() } else { 0.85 + 2.45 * rand().powi(3) };
            let radius = size * (1.2 - r * 0.0095) * strength.sqrt();
            let stretch = (0.10 + 1.28 * rand().powi(2)) * (r / 19.0).min(1.35);
            self.flecks.push(Fleck {
                from: p,
                landing: [p[0] + dx, p[1] + dy],
                radius,
                stretch,
                flight: 0.046 + 0.0028 * r + 0.034 * rand(),
                age: age - rand() * 0.026,
            });
        }
    }

    pub(super) fn settle(mut self) -> (Vec<Drop>, bool) {
        let mut moving = self.filling;
        // A later crossbar must also catch falling ink. Resolve the streams first.
        for drip in super::flow::drain(&self.feed, self.seed) {
            moving |= drip.pour(&mut self.line);
        }
        // Reserve landing sites, never the transient positions of flying drops.
        let mut sites: Vec<([f32; 2], f32)> = Vec::new();
        let settled = self.line.len();
        let mut spray = self.flecks.into_iter();
        let mut secondary = Vec::new();
        while let Some(f) = secondary.pop().or_else(|| spray.next()) {
            let radius = f.radius * (0.67 + 0.78 * f.stretch);
            let clear = |p: [f32; 2], r: f32| {
                let dx = p[0] - f.landing[0];
                let dy = p[1] - f.landing[1];
                dx * dx + dy * dy > (radius + r + 0.65).powi(2)
            };
            if self.line[..settled].iter().all(|d| clear(d.center, 0.66 * d.radius))
                && sites.iter().all(|&(p, r)| clear(p, r))
            {
                sites.push((f.landing, radius));
                moving |= f.scatter(&mut self.line);
                if f.radius > 3.15 {
                    f.splash(&mut secondary);
                }
            }
        }
        (self.line, moving)
    }
}

impl Fleck {
    // Only a large drop with a free landing site can splash. The satellites
    // leave that fixed contact point on shorter arcs of their own.
    fn splash(&self, out: &mut Vec<Fleck>) {
        let [x, y] = self.landing;
        let angle = (y - self.from[1]).atan2(x - self.from[0]);
        let count = (self.radius * 1.9) as usize;
        for i in 0..count {
            let phase = i as f32 * 2.4 + x + y;
            let (s, c) = (angle + 1.66 * phase.sin()).sin_cos();
            let length = self.radius * (2.1 + 1.15 * (phase * 0.6).cos());
            out.push(Fleck {
                from: [x, y],
                landing: [x + c * length, y + s * length],
                radius: 0.97 + 0.38 * (phase * 1.7).cos(),
                stretch: 0.41,
                flight: 0.032 + length * 0.003,
                age: self.age - self.flight,
            });
        }
    }

    fn scatter(&self, drops: &mut Vec<Drop>) -> bool {
        if self.age <= 0.0 {
            return true;
        }
        let t = (self.age / self.flight).min(1.0);
        let spread = ((self.age - self.flight) / 0.041).clamp(0.0, 1.0);
        let mut center = self.landing;
        if t < 1.0 {
            // Short ballistic arc with a little horizontal drag. Stop at contact.
            let arc = t * (1.0 - t);
            for (k, v) in center.iter_mut().enumerate() {
                *v = self.from[k] + (*v - self.from[k]) * (t + 0.24 * arc);
            }
            center[1] -= 820.0 * self.flight.powi(2) * arc;
        }
        let radius = self.radius * (0.67 + 0.33 * spread * (2.0 - spread));
        // The contact patch spreads along the incoming trajectory, leaving a
        // rounded body and a narrower, asymmetric point in the direction of travel.
        let tail = self.stretch * spread;
        drops.push(Drop { center, radius, mass: 1.08 - 0.10 * tail });
        if tail > 0.0 {
            let step = tail * radius / distance(self.from, self.landing);
            let n = (self.stretch / 0.45).ceil() as usize;
            for i in 1..=n {
                let u = i as f32 / n as f32;
                let tip = [0, 1].map(|j| center[j] + (self.landing[j] - self.from[j]) * step * u);
                let radius = radius * (1.0 - 0.4 * u);
                drops.push(Drop { center: tip, radius, mass: 1.55 * tail / n as f32 });
            }
        }
        spread < 1.0
    }
}
