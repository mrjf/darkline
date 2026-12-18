//! Randomness belongs to a take and to fixed locations on the paper. Sampling
//! the same spot at a different frame rate or print resolution never resamples it.

pub struct Random(pub u32);

pub fn mix(mut n: u32) -> u32 {
    n = (n ^ (n >> 16)).wrapping_mul(0x7feb_352d);
    n = (n ^ (n >> 15)).wrapping_mul(0x846c_a68b);
    n ^ (n >> 16)
}

impl Random {
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        (mix(self.0) >> 8) as f32 / 16_777_216.0
    }

    pub fn signed(&mut self) -> f32 {
        2.0 * self.unit() - 1.0
    }
}

// Smooth variations over distance instead of independent jitter at each sample.
pub fn noise(seed: u32, x: f32) -> f32 {
    let i = x.floor() as i32 as u32;
    let f = x - x.floor();
    let at = |j| Random(seed ^ j).signed();
    let a = at(i);
    a + (at(i.wrapping_add(1)) - a) * f * f * (3.0 - 2.0 * f)
}
