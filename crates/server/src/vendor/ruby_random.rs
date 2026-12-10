const N: usize = 624;
const M: usize = 397;
const MATRIX_A: u32 = 0x9908_b0df;
const UPPER_MASK: u32 = 0x8000_0000;
const LOWER_MASK: u32 = 0x7fff_ffff;

pub struct Random {
    state: [u32; N],
    index: usize,
}

impl Random {
    pub fn new(seed: u128) -> Self {
        let mut words = Vec::new();
        let mut rest = seed;
        while rest > 0 {
            words.push((rest & 0xffff_ffff) as u32);
            rest >>= 32;
        }
        if words.is_empty() {
            words.push(0);
        }
        Self::from_words(&words)
    }

    pub fn from_words(words: &[u32]) -> Self {
        let mut random = Self {
            state: [0; N],
            index: N,
        };
        if words.len() <= 1 {
            random.init_genrand(words.first().copied().unwrap_or(0));
        } else {
            let mut len = words.len();
            if words[len - 1] == 1 {
                len -= 1;
            }
            random.init_by_array(&words[..len]);
        }
        random
    }

    fn init_genrand(&mut self, seed: u32) {
        self.state[0] = seed;
        for index in 1..N {
            let previous = self.state[index - 1];
            self.state[index] = 1_812_433_253u32
                .wrapping_mul(previous ^ (previous >> 30))
                .wrapping_add(index as u32);
        }
        self.index = N;
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19_650_218);
        let mut i = 1usize;
        let mut j = 0usize;
        let mut k = N.max(key.len());
        while k > 0 {
            let previous = self.state[i - 1];
            self.state[i] = (self.state[i]
                ^ ((previous ^ (previous >> 30)).wrapping_mul(1_664_525)))
            .wrapping_add(key[j])
            .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.state[0] = self.state[N - 1];
                i = 1;
            }
            if j >= key.len() {
                j = 0;
            }
            k -= 1;
        }
        let mut k = N - 1;
        while k > 0 {
            let previous = self.state[i - 1];
            self.state[i] = (self.state[i]
                ^ ((previous ^ (previous >> 30)).wrapping_mul(1_566_083_941)))
            .wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.state[0] = self.state[N - 1];
                i = 1;
            }
            k -= 1;
        }
        self.state[0] = 0x8000_0000;
        self.index = N;
    }

    fn next_state(&mut self) {
        for index in 0..N - M {
            let y = (self.state[index] & UPPER_MASK) | (self.state[index + 1] & LOWER_MASK);
            self.state[index] = self.state[index + M] ^ (y >> 1) ^ ((y & 1) * MATRIX_A);
        }
        for index in N - M..N - 1 {
            let y = (self.state[index] & UPPER_MASK) | (self.state[index + 1] & LOWER_MASK);
            self.state[index] = self.state[index + M - N] ^ (y >> 1) ^ ((y & 1) * MATRIX_A);
        }
        let y = (self.state[N - 1] & UPPER_MASK) | (self.state[0] & LOWER_MASK);
        self.state[N - 1] = self.state[M - 1] ^ (y >> 1) ^ ((y & 1) * MATRIX_A);
        self.index = 0;
    }

    pub fn genrand_int32(&mut self) -> u32 {
        if self.index >= N {
            self.next_state();
        }
        let mut y = self.state[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    pub fn rand_below(&mut self, max: u64) -> u64 {
        if max == 0 {
            return 0;
        }
        self.limited_rand(max - 1)
    }

    fn limited_rand(&mut self, limit: u64) -> u64 {
        if limit == 0 {
            return 0;
        }
        let mut mask = limit;
        mask |= mask >> 1;
        mask |= mask >> 2;
        mask |= mask >> 4;
        mask |= mask >> 8;
        mask |= mask >> 16;
        mask |= mask >> 32;
        'retry: loop {
            let mut val = 0u64;
            for shift in [32usize, 0] {
                if (mask >> shift) & 0xffff_ffff == 0 {
                    continue;
                }
                val |= u64::from(self.genrand_int32()) << shift;
                val &= mask;
                if limit < val {
                    continue 'retry;
                }
            }
            return val;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_draws_match_the_ruby_oracle() {
        for (seed, expected) in [
            (0u128, 44u64),
            (1, 37),
            (2, 40),
            (3, 24),
            (42, 51),
            (99, 1),
            (100, 8),
            (255, 51),
            (256, 32),
            (65_535, 42),
            (4_294_967_295, 35),
            (4_294_967_296, 77),
            (4_294_967_297, 74),
            (109_252_123_456_789_012, 26),
            (113_114_510_000_000_001, 32),
            (18_446_744_073_709_551_615, 40),
            (12_345_678_901_234_567_890, 42),
        ] {
            assert_eq!(Random::new(seed).rand_below(100), expected, "seed {seed}");
        }
    }
}
