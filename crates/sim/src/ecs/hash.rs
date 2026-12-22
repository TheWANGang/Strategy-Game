/// FNV-1a, 64-bit: a simple hash that gives the same answer on every platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self::new()
    }
}

impl Fnv {
    #[must_use]
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }

    pub fn write_u8(&mut self, v: u8) {
        self.write_bytes(&[v]);
    }

    pub fn write_u16(&mut self, v: u16) {
        self.write_bytes(&v.to_le_bytes());
    }

    pub fn write_u32(&mut self, v: u32) {
        self.write_bytes(&v.to_le_bytes());
    }

    pub fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    /// A string, prefixed with its length so that neighbouring strings cannot run together.
    pub fn write_str(&mut self, s: &str) {
        self.write_u64(s.len() as u64);
        self.write_bytes(s.as_bytes());
    }

    #[must_use]
    pub const fn finish(&self) -> u64 {
        self.0
    }
}

/// How a component feeds itself into the state hash. Feed every field, in a fixed order.
pub trait StateHash {
    fn hash_into(&self, h: &mut Fnv);
}

impl StateHash for u8 {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(*self);
    }
}

impl StateHash for u16 {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u16(*self);
    }
}

impl StateHash for u32 {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u32(*self);
    }
}

impl StateHash for u64 {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(*self);
    }
}

impl StateHash for bool {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u8(u8::from(*self));
    }
}

impl StateHash for String {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_str(self);
    }
}

impl StateHash for () {
    fn hash_into(&self, _: &mut Fnv) {}
}

impl<T: StateHash> StateHash for Option<T> {
    fn hash_into(&self, h: &mut Fnv) {
        match self {
            None => h.write_u8(0),
            Some(v) => {
                h.write_u8(1);
                v.hash_into(h);
            }
        }
    }
}

impl<T: StateHash> StateHash for Vec<T> {
    fn hash_into(&self, h: &mut Fnv) {
        h.write_u64(self.len() as u64);
        for v in self {
            v.hash_into(h);
        }
    }
}
