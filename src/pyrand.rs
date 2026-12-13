//! CPython's `random.Random` for a string seed: MT19937 seeded through `init_by_array` with the words of
//! `int.from_bytes(s.encode() + sha512(s.encode()).digest(), "big")`, `random()` from two draws (53 bits),
//! `uniform(a, b) = a + (b - a) * random()` and `gauss()` with its cached second value.

use sha2::{Digest, Sha512};

const N: usize = 624;
const M: usize = 397;

pub struct Random {
    mt: [u32; N],
    mti: usize,
    gauss_next: Option<f64>,
}

impl Random {
    /// `random.Random(s)` for a `str` seed (seed version 2).
    pub fn seeded(s: &str) -> Random {
        let mut be: Vec<u8> = s.as_bytes().to_vec();
        be.extend_from_slice(&Sha512::digest(s.as_bytes()));
        // the integer's little-endian 32-bit words, as many as its bit length needs
        let mut le: Vec<u8> = be.into_iter().rev().collect();
        while le.len() > 1 && *le.last().unwrap() == 0 {
            le.pop();
        }
        while !le.len().is_multiple_of(4) {
            le.push(0);
        }
        let key: Vec<u32> = le
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let mut r = Random {
            mt: [0; N],
            mti: N + 1,
            gauss_next: None,
        };
        r.init_by_array(&key);
        r
    }

    fn init_genrand(&mut self, s: u32) {
        self.mt[0] = s;
        for i in 1..N {
            let prev = self.mt[i - 1];
            self.mt[i] = 1812433253u32
                .wrapping_mul(prev ^ (prev >> 30))
                .wrapping_add(i as u32);
        }
        self.mti = N;
    }

    fn init_by_array(&mut self, key: &[u32]) {
        self.init_genrand(19650218);
        let (mut i, mut j) = (1usize, 0usize);
        let klen = key.len();
        let mut k = if N > klen { N } else { klen };
        while k > 0 {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1664525))
                .wrapping_add(key[j])
                .wrapping_add(j as u32);
            i += 1;
            j += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            if j >= klen {
                j = 0;
            }
            k -= 1;
        }
        k = N - 1;
        while k > 0 {
            let prev = self.mt[i - 1];
            self.mt[i] = (self.mt[i] ^ (prev ^ (prev >> 30)).wrapping_mul(1566083941))
                .wrapping_sub(i as u32);
            i += 1;
            if i >= N {
                self.mt[0] = self.mt[N - 1];
                i = 1;
            }
            k -= 1;
        }
        self.mt[0] = 0x8000_0000;
    }

    fn genrand(&mut self) -> u32 {
        const MAG01: [u32; 2] = [0, 0x9908_b0df];
        if self.mti >= N {
            let mut kk = 0;
            while kk < N - M {
                let y = (self.mt[kk] & 0x8000_0000) | (self.mt[kk + 1] & 0x7fff_ffff);
                self.mt[kk] = self.mt[kk + M] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
                kk += 1;
            }
            while kk < N - 1 {
                let y = (self.mt[kk] & 0x8000_0000) | (self.mt[kk + 1] & 0x7fff_ffff);
                self.mt[kk] = self.mt[kk + M - N] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
                kk += 1;
            }
            let y = (self.mt[N - 1] & 0x8000_0000) | (self.mt[0] & 0x7fff_ffff);
            self.mt[N - 1] = self.mt[M - 1] ^ (y >> 1) ^ MAG01[(y & 1) as usize];
            self.mti = 0;
        }
        let mut y = self.mt[self.mti];
        self.mti += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^= y >> 18;
        y
    }

    /// `random()`: [0, 1) with 53 random bits.
    pub fn random(&mut self) -> f64 {
        let a = (self.genrand() >> 5) as f64;
        let b = (self.genrand() >> 6) as f64;
        (a * 67108864.0 + b) * (1.0 / 9007199254740992.0)
    }

    pub fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.random()
    }

    pub fn gauss(&mut self, mu: f64, sigma: f64) -> f64 {
        let z = match self.gauss_next.take() {
            Some(z) => z,
            None => {
                let x2pi = self.random() * std::f64::consts::TAU;
                let g2rad = (-2.0 * (1.0 - self.random()).ln()).sqrt();
                self.gauss_next = Some(x2pi.sin() * g2rad);
                x2pi.cos() * g2rad
            }
        };
        mu + z * sigma
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values from CPython 3.12: `r = random.Random("27:hero/desk")`; three `random()`, two `gauss(0, 0.4)`,
    /// one `uniform(14, 1266)`.
    #[test]
    fn matches_cpython() {
        let mut r = Random::seeded("27:hero/desk");
        assert_eq!(r.random(), 0.8112726434790378);
        assert_eq!(r.random(), 0.22493862623075267);
        assert_eq!(r.random(), 0.3811337246850188);
        assert_eq!(r.gauss(0.0, 0.4), -0.05659651597557363);
        assert_eq!(r.gauss(0.0, 0.4), -0.09011089944152337);
        assert_eq!(r.uniform(14.0, 1266.0), 744.9382427500647);
    }
}
