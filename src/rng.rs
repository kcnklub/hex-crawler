pub trait Rng {
    /// Uniform integer in `0..n`.
    fn below(&mut self, n: u32) -> u32;

    fn d6(&mut self) -> u8 {
        self.below(6) as u8 + 1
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

/// PCG32 with quad_rand's seeding and range mapping, owned per game. This is the only production
/// generator: the window seeds it from HEX_CRAWLER_SEED and the sim seeds it from the game's seed,
/// so a sim seed and a window seed are the same number for the same map.
#[derive(Clone, Debug)]
pub struct Pcg {
    state: u64,
}

impl Pcg {
    const MUL: u64 = 6364136223846793005;
    const INC: u64 = 1442695040888963407;

    /// Same state as `quad_rand::RandGenerator::srand(seed)`.
    pub fn seeded(seed: u64) -> Pcg {
        let mut p = Pcg { state: 0 };
        p.next_u32();
        p.state = p.state.wrapping_add(seed);
        p.next_u32();
        p
    }

    fn next_u32(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(Self::MUL).wrapping_add(Self::INC);
        let x = (((old >> 18) ^ old) >> 27) as u32;
        x.rotate_right((old >> 59) as u32)
    }
}

impl Rng for Pcg {
    /// quad_rand's `gen_range(0, n)` for u32: scale through f64 and truncate.
    fn below(&mut self, n: u32) -> u32 {
        (self.next_u32() as f64 / (u32::MAX as f64 + 1.0) * n as f64) as u32
    }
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
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) % n as u64) as u32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::doubles::{Lcg, Script};
    use super::{Pcg, Rng};

    #[test]
    fn pcg_replays_macroquads_generator() {
        for seed in [0, 1, 42, 1234567, u64::MAX] {
            let reference = macroquad::rand::RandGenerator::new();
            reference.srand(seed);
            let mut ours = Pcg::seeded(seed);
            for n in [1, 2, 6, 7, 37, 1000, u32::MAX] {
                for _ in 0..200 {
                    assert_eq!(ours.below(n), reference.gen_range(0, n), "seed {seed} n {n}");
                }
            }
        }
    }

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
