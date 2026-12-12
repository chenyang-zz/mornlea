/*
Copyright 2009 The Go Authors.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google LLC nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
*/

//! Compatibility port of Go 1.26.0 math/rand rng.go and rand.go.
//! The cooked state and private Shuffle sampler preserve existing world seeds.

mod cooked;
use cooked::COOKED;

const MODULUS: i64 = 2_147_483_647;

struct Random {
    tap: usize,
    feed: usize,
    state: [u64; 607],
}

impl Random {
    fn new(seed: i64) -> Self {
        let mut normalized = seed % MODULUS;
        if normalized < 0 {
            normalized += MODULUS;
        }
        if normalized == 0 {
            normalized = 89_482_311;
        }
        let mut random = Self {
            tap: 0,
            feed: 334,
            state: [0; 607],
        };
        let mut x = normalized;
        for i in -20i32..607 {
            x = seed_step(x);
            if i >= 0 {
                let mut word = (x as u64) << 40;
                x = seed_step(x);
                word ^= (x as u64) << 20;
                x = seed_step(x);
                word ^= x as u64;
                word ^= COOKED[i as usize] as u64;
                random.state[i as usize] = word;
            }
        }
        random
    }

    fn uint32(&mut self) -> u32 {
        self.tap = if self.tap == 0 { 606 } else { self.tap - 1 };
        self.feed = if self.feed == 0 { 606 } else { self.feed - 1 };
        let word = self.state[self.feed].wrapping_add(self.state[self.tap]);
        self.state[self.feed] = word;
        ((word & ((1u64 << 63) - 1)) >> 31) as u32
    }

    fn shuffle_index(&mut self, n: u32) -> usize {
        let mut product = u64::from(self.uint32()) * u64::from(n);
        let mut low = product as u32;
        if low < n {
            let threshold = 0u32.wrapping_sub(n) % n;
            while low < threshold {
                product = u64::from(self.uint32()) * u64::from(n);
                low = product as u32;
            }
        }
        (product >> 32) as usize
    }
}

fn seed_step(x: i64) -> i64 {
    let next = 48_271 * (x % 44_488) - 3_399 * (x / 44_488);
    if next < 0 { next + MODULUS } else { next }
}

pub(super) fn permutation(seed: i64) -> [u8; 512] {
    let mut base: [u8; 256] = std::array::from_fn(|i| i as u8);
    let mut random = Random::new(seed);
    for i in (1..256).rev() {
        let j = random.shuffle_index((i + 1) as u32);
        base.swap(i, j);
    }
    let mut perm = [0; 512];
    perm[..256].copy_from_slice(&base);
    perm[256..].copy_from_slice(&base);
    perm
}
