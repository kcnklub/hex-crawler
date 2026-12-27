//! The randomness interface (`Rng`), so the rules never touch a real random source. The live
//! generator is `MacroRng` in session.rs; the test versions (always zero, scripted, seeded)
//! live here. Also `mixed`, for pictures that vary but draw the same every time.

pub trait Rng {
    /// Uniform integer in `0..n`.
    fn below(&mut self, n: u32) -> u32;

    fn d6(&mut self) -> u8 {
        self.below(6) as u8 + 1
    }

    fn d20(&mut self) -> u8 {
        self.below(20) as u8 + 1
    }

    fn shuffle<T>(&mut self, xs: &mut [T]) {
        for i in (1..xs.len()).rev() {
            let j = self.below(i as u32 + 1) as usize;
            xs.swap(i, j);
        }
    }

    fn choose<'a, T>(&mut self, xs: &'a [T]) -> Option<&'a T> {
        if xs.is_empty() {
            None
        } else {
            Some(&xs[self.below(xs.len() as u32) as usize])
        }
    }
}

/// A well-scrambled number from `x`, the same every time (SplitMix64's finaliser).
pub fn mixed(x: u64) -> u64 {
    let x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[cfg(test)]
pub mod doubles {
    use super::Rng;

    pub struct Zero;

    impl Rng for Zero {
        fn below(&mut self, _: u32) -> u32 {
            0
        }
    }

    pub struct Script(pub Vec<u32>);

    impl Rng for Script {
        fn below(&mut self, n: u32) -> u32 {
            if self.0.is_empty() {
                0
            } else {
                self.0.remove(0) % n
            }
        }
    }

    pub struct Lcg(pub u64);

    impl Rng for Lcg {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) % n as u64) as u32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Rng;
    use super::doubles::{Lcg, Script};

    #[test]
    fn shuffle_permutes_and_replays_the_scripted_order() {
        let mut xs = [1, 2, 3, 4, 5];
        Script(vec![0, 0, 0, 0]).shuffle(&mut xs);
        assert_eq!(xs, [2, 3, 4, 5, 1]);
        let mut ys: Vec<u32> = (0..20).collect();
        Lcg(7).shuffle(&mut ys);
        let mut sorted = ys.clone();
        sorted.sort();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn choose_returns_none_on_empty_and_an_element_otherwise() {
        assert_eq!(Script(vec![]).choose::<u8>(&[]), None);
        assert_eq!(Script(vec![4]).choose(&[10, 20, 30]), Some(&20));
    }
}
