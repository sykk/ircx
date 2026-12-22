//! Linear resampling between a device's rate and the call's.
//!
//! Linear is enough for speech between 44.1 and 48 kHz, which is what devices
//! offer. Anything bigger is not worth its weight here.

pub(crate) struct Resampler {
    step: f64,
    /// Where the next output sample sits, in input samples from the start of
    /// the next call's input. `-1` is the last sample of the previous call.
    position: f64,
    last: f32,
}

impl Resampler {
    pub(crate) fn new(from: u32, to: u32) -> Self {
        Self {
            step: f64::from(from) / f64::from(to),
            position: 0.0,
            last: 0.0,
        }
    }

    pub(crate) fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if self.step == 1.0 {
            output.extend_from_slice(input);
            return;
        }
        let len = input.len() as f64;
        while self.position < len - 1.0 {
            let below = self.position.floor();
            let at = below as isize;
            let fraction = (self.position - below) as f32;
            let a = match at {
                -1 => self.last,
                _ => input[at as usize],
            };
            let b = input[(at + 1) as usize];
            output.push(a + (b - a) * fraction);
            self.position += self.step;
        }
        self.position -= len;
        self.last = input[input.len() - 1];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_rate_passes_through() {
        let mut resampler = Resampler::new(48_000, 48_000);
        let mut out = Vec::new();
        resampler.process(&[0.1, 0.2, 0.3], &mut out);
        assert_eq!(out, [0.1, 0.2, 0.3]);
    }

    #[test]
    fn keeps_the_ratio_across_calls() {
        let mut resampler = Resampler::new(44_100, 48_000);
        let mut out = Vec::new();
        for _ in 0..100 {
            resampler.process(&[0.5; 441], &mut out);
        }
        // A second of 44.1 kHz is a second of 48 kHz, give or take a sample.
        assert!((47_999..=48_001).contains(&out.len()), "{}", out.len());
        assert!(out.iter().skip(1).all(|sample| (sample - 0.5).abs() < 1e-6));

        let mut down = Resampler::new(48_000, 44_100);
        let mut out = Vec::new();
        for _ in 0..100 {
            down.process(&[0.0; 480], &mut out);
        }
        assert!((44_099..=44_101).contains(&out.len()), "{}", out.len());
    }
}
