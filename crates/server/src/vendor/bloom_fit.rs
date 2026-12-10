//! The bloom_fit gem: `BloomFit` over its `CBloomFilter` extension. A key is hashed once with
//! djb2 (an `unsigned long`) and each of the `k` probes XORs a salt from the CRC table in.

use crate::vendor::msgpack::Value;

/// `ext/cbloomfilter/salts.h`.
const SALTS: [u32; 256] = [
    0x00000000, 0x77073096, 0xee0e612c, 0x990951ba, 0x076dc419, 0x706af48f, 0xe963a535, 0x9e6495a3,
    0x0edb8832, 0x79dcb8a4, 0xe0d5e91e, 0x97d2d988, 0x09b64c2b, 0x7eb17cbd, 0xe7b82d07, 0x90bf1d91,
    0x1db71064, 0x6ab020f2, 0xf3b97148, 0x84be41de, 0x1adad47d, 0x6ddde4eb, 0xf4d4b551, 0x83d385c7,
    0x136c9856, 0x646ba8c0, 0xfd62f97a, 0x8a65c9ec, 0x14015c4f, 0x63066cd9, 0xfa0f3d63, 0x8d080df5,
    0x3b6e20c8, 0x4c69105e, 0xd56041e4, 0xa2677172, 0x3c03e4d1, 0x4b04d447, 0xd20d85fd, 0xa50ab56b,
    0x35b5a8fa, 0x42b2986c, 0xdbbbc9d6, 0xacbcf940, 0x32d86ce3, 0x45df5c75, 0xdcd60dcf, 0xabd13d59,
    0x26d930ac, 0x51de003a, 0xc8d75180, 0xbfd06116, 0x21b4f4b5, 0x56b3c423, 0xcfba9599, 0xb8bda50f,
    0x2802b89e, 0x5f058808, 0xc60cd9b2, 0xb10be924, 0x2f6f7c87, 0x58684c11, 0xc1611dab, 0xb6662d3d,
    0x76dc4190, 0x01db7106, 0x98d220bc, 0xefd5102a, 0x71b18589, 0x06b6b51f, 0x9fbfe4a5, 0xe8b8d433,
    0x7807c9a2, 0x0f00f934, 0x9609a88e, 0xe10e9818, 0x7f6a0dbb, 0x086d3d2d, 0x91646c97, 0xe6635c01,
    0x6b6b51f4, 0x1c6c6162, 0x856530d8, 0xf262004e, 0x6c0695ed, 0x1b01a57b, 0x8208f4c1, 0xf50fc457,
    0x65b0d9c6, 0x12b7e950, 0x8bbeb8ea, 0xfcb9887c, 0x62dd1ddf, 0x15da2d49, 0x8cd37cf3, 0xfbd44c65,
    0x4db26158, 0x3ab551ce, 0xa3bc0074, 0xd4bb30e2, 0x4adfa541, 0x3dd895d7, 0xa4d1c46d, 0xd3d6f4fb,
    0x4369e96a, 0x346ed9fc, 0xad678846, 0xda60b8d0, 0x44042d73, 0x33031de5, 0xaa0a4c5f, 0xdd0d7cc9,
    0x5005713c, 0x270241aa, 0xbe0b1010, 0xc90c2086, 0x5768b525, 0x206f85b3, 0xb966d409, 0xce61e49f,
    0x5edef90e, 0x29d9c998, 0xb0d09822, 0xc7d7a8b4, 0x59b33d17, 0x2eb40d81, 0xb7bd5c3b, 0xc0ba6cad,
    0xedb88320, 0x9abfb3b6, 0x03b6e20c, 0x74b1d29a, 0xead54739, 0x9dd277af, 0x04db2615, 0x73dc1683,
    0xe3630b12, 0x94643b84, 0x0d6d6a3e, 0x7a6a5aa8, 0xe40ecf0b, 0x9309ff9d, 0x0a00ae27, 0x7d079eb1,
    0xf00f9344, 0x8708a3d2, 0x1e01f268, 0x6906c2fe, 0xf762575d, 0x806567cb, 0x196c3671, 0x6e6b06e7,
    0xfed41b76, 0x89d32be0, 0x10da7a5a, 0x67dd4acc, 0xf9b9df6f, 0x8ebeeff9, 0x17b7be43, 0x60b08ed5,
    0xd6d6a3e8, 0xa1d1937e, 0x38d8c2c4, 0x4fdff252, 0xd1bb67f1, 0xa6bc5767, 0x3fb506dd, 0x48b2364b,
    0xd80d2bda, 0xaf0a1b4c, 0x36034af6, 0x41047a60, 0xdf60efc3, 0xa867df55, 0x316e8eef, 0x4669be79,
    0xcb61b38c, 0xbc66831a, 0x256fd2a0, 0x5268e236, 0xcc0c7795, 0xbb0b4703, 0x220216b9, 0x5505262f,
    0xc5ba3bbe, 0xb2bd0b28, 0x2bb45a92, 0x5cb36a04, 0xc2d7ffa7, 0xb5d0cf31, 0x2cd99e8b, 0x5bdeae1d,
    0x9b64c2b0, 0xec63f226, 0x756aa39c, 0x026d930a, 0x9c0906a9, 0xeb0e363f, 0x72076785, 0x05005713,
    0x95bf4a82, 0xe2b87a14, 0x7bb12bae, 0x0cb61b38, 0x92d28e9b, 0xe5d5be0d, 0x7cdcefb7, 0x0bdbdf21,
    0x86d3d2d4, 0xf1d4e242, 0x68ddb3f8, 0x1fda836e, 0x81be16cd, 0xf6b9265b, 0x6fb077e1, 0x18b74777,
    0x88085ae6, 0xff0f6a70, 0x66063bca, 0x11010b5c, 0x8f659eff, 0xf862ae69, 0x616bffd3, 0x166ccf45,
    0xa00ae278, 0xd70dd2ee, 0x4e048354, 0x3903b3c2, 0xa7672661, 0xd06016f7, 0x4969474d, 0x3e6e77db,
    0xaed16a4a, 0xd9d65adc, 0x40df0b66, 0x37d83bf0, 0xa9bcae53, 0xdebb9ec5, 0x47b2cf7f, 0x30b5ffe9,
    0xbdbdf21c, 0xcabac28a, 0x53b39330, 0x24b4a3a6, 0xbad03605, 0xcdd70693, 0x54de5729, 0x23d967bf,
    0xb3667a2e, 0xc4614ab8, 0x5d681b02, 0x2a6f2b94, 0xb40bbe37, 0xc30c8ea1, 0x5a05df1b, 0x2d02ef8d,
];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// `ArgumentError`.
    #[error("{0}")]
    Argument(String),
    /// `RangeError`.
    #[error("{0}")]
    Range(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BloomFit {
    m: i32,
    k: i32,
    bits: Vec<u8>,
}

/// `djb2` over the key's bytes, in a 64-bit `unsigned long`.
fn djb2(key: &[u8]) -> u64 {
    key.iter().fold(5381_u64, |hash, byte| {
        (hash << 5)
            .wrapping_add(hash)
            .wrapping_add(u64::from(*byte))
    })
}

impl BloomFit {
    /// `BloomFit.new(capacity:, false_positive_rate:)`. `size / capacity` is Integer division.
    pub fn new(capacity: i64, false_positive_rate: f64) -> Result<Self, Error> {
        if capacity <= 0 {
            return Err(Error::Argument("capacity must be > 0".to_owned()));
        }
        if false_positive_rate <= 0.0 || false_positive_rate >= 1.0 {
            return Err(Error::Argument(
                "false_positive_rate must be between 0 and 1".to_owned(),
            ));
        }
        let ln2 = std::f64::consts::LN_2;
        let size = (-(capacity as f64) * false_positive_rate.ln() / ln2.powi(2)).ceil() as i64;
        let hashes = ((size.div_euclid(capacity)) as f64 * ln2).ceil() as i64;
        Self::with_size(size, hashes)
    }

    /// `BloomFit.new(size:, hashes:)`, `CBloomFilter#initialize`: the bitmap keeps one padding
    /// byte.
    pub fn with_size(size: i64, hashes: i64) -> Result<Self, Error> {
        if size > i64::from(i32::MAX - 15) {
            return Err(Error::Range("bit length is too large"));
        }
        if hashes > i64::from(i32::MAX) {
            return Err(Error::Range("hash length is too large"));
        }
        if size < 1 {
            return Err(Error::Argument("bit length must be >= 1".to_owned()));
        }
        if hashes < 1 {
            return Err(Error::Argument("hash length must be >= 1".to_owned()));
        }
        if hashes > SALTS.len() as i64 {
            return Err(Error::Argument(format!(
                "hash length must be <= {}",
                SALTS.len()
            )));
        }
        let m = size as i32;
        Ok(Self {
            m,
            k: hashes as i32,
            bits: vec![0; ((m + 15) / 8) as usize],
        })
    }

    pub fn m(&self) -> i32 {
        self.m
    }

    pub fn k(&self) -> i32 {
        self.k
    }

    pub fn bitmap(&self) -> &[u8] {
        &self.bits
    }

    pub fn set_bits(&self) -> i64 {
        self.bits
            .iter()
            .map(|byte| i64::from(byte.count_ones()))
            .sum()
    }

    /// `empty?`, which is also what `blank?` answers.
    pub fn is_empty(&self) -> bool {
        self.set_bits() == 0
    }

    fn indexes(&self, key: &str) -> impl Iterator<Item = usize> + '_ {
        let hash = djb2(key.as_bytes());
        let m = u64::from(self.m as u32);
        SALTS[..self.k as usize]
            .iter()
            .map(move |salt| ((hash ^ u64::from(*salt)) % m) as usize)
    }

    pub fn add(&mut self, key: &str) {
        let indexes: Vec<usize> = self.indexes(key).collect();
        for index in indexes {
            self.bits[index / 8] |= 1 << (index % 8);
        }
    }

    pub fn include(&self, key: &str) -> bool {
        self.indexes(key)
            .all(|index| (self.bits[index / 8] >> (index % 8)) & 1 == 1)
    }

    /// `marshal_dump`: `[size, hashes, bitmap]`, the bitmap a binary string.
    pub fn marshal_dump(&self) -> Value {
        Value::Array(vec![
            Value::Int(i64::from(self.m)),
            Value::Int(i64::from(self.k)),
            Value::Bin(self.bits.clone()),
        ])
    }

    /// `marshal_load`: a filter of that size, with the bitmap loaded (its padding bits cleared)
    /// when there is one.
    pub fn marshal_load(value: &Value) -> Result<Self, Error> {
        let items = value.as_array().unwrap_or_default();
        let integer = |index: usize| {
            items
                .get(index)
                .and_then(Value::as_i64)
                .ok_or_else(|| Error::Argument("size and hashes must be integers".to_owned()))
        };
        let mut filter = Self::with_size(integer(0)?, integer(1)?)?;
        match items.get(2) {
            None | Some(Value::Nil) => {}
            Some(Value::Bin(bitmap)) => filter.load(bitmap)?,
            Some(Value::Str(bitmap)) => filter.load(bitmap.as_bytes())?,
            Some(_) => return Err(Error::Argument("bitmap must be a string".to_owned())),
        }
        Ok(filter)
    }

    fn load(&mut self, bitmap: &[u8]) -> Result<(), Error> {
        if bitmap.len() != self.bits.len() {
            return Err(Error::Argument(format!(
                "bitmap length must be {} bytes",
                self.bits.len()
            )));
        }
        self.bits.copy_from_slice(bitmap);
        let full_bytes = (self.m / 8) as usize;
        let remaining_bits = self.m % 8;
        let mut cleared_from = full_bytes;
        if remaining_bits > 0 {
            self.bits[full_bytes] &= (1_u8 << remaining_bits) - 1;
            cleared_from += 1;
        }
        self.bits[cleared_from..].fill(0);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_follow_the_capacity_and_rate() {
        let filter = BloomFit::new(50, 0.0001).unwrap();
        assert_eq!((filter.m(), filter.k()), (959, 14));
        assert_eq!(filter.bitmap().len(), 121);
    }

    #[test]
    fn added_keys_are_found_and_survive_a_dump() {
        let mut filter = BloomFit::new(50, 0.0001).unwrap();
        assert!(filter.is_empty());
        filter.add("salt:remote.example");
        assert!(filter.include("salt:remote.example"));
        assert!(!filter.include("salt:other.example"));
        let restored = BloomFit::marshal_load(&filter.marshal_dump()).unwrap();
        assert_eq!(restored, filter);
    }

    #[test]
    fn loading_clears_the_padding() {
        let filter = BloomFit::marshal_load(&Value::Array(vec![
            Value::Int(10),
            Value::Int(1),
            Value::Bin(vec![0xff; 3]),
        ]))
        .unwrap();
        assert_eq!(filter.bitmap(), [0xff, 0x03, 0x00]);
        assert!(BloomFit::marshal_load(&Value::Array(vec![
            Value::Int(10),
            Value::Int(1),
            Value::Bin(vec![0; 2]),
        ]))
        .is_err());
    }
}
