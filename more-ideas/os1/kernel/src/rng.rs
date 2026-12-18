//! ChaCha20 random generator with fast key erasure: every request replaces
//! the key, so a later leak of kernel memory reveals nothing already issued.

pub struct Rng {
    key: [u32; 8],
}

impl Rng {
    pub fn new(seed: [u8; 32]) -> Rng {
        let mut key = [0; 8];
        for (k, c) in key.iter_mut().zip(seed.chunks_exact(4)) {
            *k = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        }
        Rng { key }
    }
    /// Stir in hardware entropy and timing.
    pub fn mix(&mut self, v: u64) {
        self.key[0] ^= v as u32;
        self.key[1] ^= (v >> 32) as u32;
        let b = block(&self.key, u32::MAX);
        self.key.copy_from_slice(&b[..8]);
    }
    pub fn fill(&mut self, out: &mut [u8]) {
        let first = block(&self.key, 0);
        for (i, chunk) in out.chunks_mut(64).enumerate() {
            for (c, w) in chunk.chunks_mut(4).zip(block(&self.key, i as u32 + 1)) {
                c.copy_from_slice(&w.to_le_bytes()[..c.len()]);
            }
        }
        self.key.copy_from_slice(&first[..8]);
    }
}

fn block(key: &[u32; 8], counter: u32) -> [u32; 16] {
    let mut s = [0u32; 16];
    s[..4].copy_from_slice(&[0x6170_7865, 0x3320_646E, 0x7962_2D32, 0x6B20_6574]);
    s[4..12].copy_from_slice(key);
    s[12] = counter;
    let init = s;
    let mut q = |a: usize, b: usize, c: usize, d: usize| {
        s[a] = s[a].wrapping_add(s[b]);
        s[d] = (s[d] ^ s[a]).rotate_left(16);
        s[c] = s[c].wrapping_add(s[d]);
        s[b] = (s[b] ^ s[c]).rotate_left(12);
        s[a] = s[a].wrapping_add(s[b]);
        s[d] = (s[d] ^ s[a]).rotate_left(8);
        s[c] = s[c].wrapping_add(s[d]);
        s[b] = (s[b] ^ s[c]).rotate_left(7);
    };
    for _ in 0..10 {
        q(0, 4, 8, 12);
        q(1, 5, 9, 13);
        q(2, 6, 10, 14);
        q(3, 7, 11, 15);
        q(0, 5, 10, 15);
        q(1, 6, 11, 12);
        q(2, 7, 8, 13);
        q(3, 4, 9, 14);
    }
    for (a, b) in s.iter_mut().zip(init) {
        *a = a.wrapping_add(b);
    }
    s
}
