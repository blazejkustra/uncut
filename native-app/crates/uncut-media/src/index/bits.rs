/// Bits of a parameter set, first bit first. Reading past the end gives nothing.
pub struct Bits {
    data: Vec<u8>,
    at: usize,
}

const MAX_ZEROS: u32 = 31;

impl Bits {
    /// The payload of a NAL unit without its header: the bytes that keep start codes out of the
    /// stream (the 3 in 0, 0, 3) are left out.
    pub fn of_payload(payload: &[u8]) -> Self {
        let mut data = Vec::with_capacity(payload.len());
        let mut zeros = 0;
        for &byte in payload {
            if zeros >= 2 && byte == 3 {
                zeros = 0;
                continue;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            data.push(byte);
        }
        Self { data, at: 0 }
    }

    pub fn flag(&mut self) -> Option<bool> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(bit == 1)
    }

    pub fn unsigned(&mut self, count: u32) -> Option<u32> {
        (0..count).try_fold(0_u32, |value, _| Some(value << 1 | u32::from(self.flag()?)))
    }

    pub fn skip(&mut self, count: usize) -> Option<()> {
        let end = self.at + count;
        (end <= self.data.len() * 8).then(|| self.at = end)
    }

    /// An unsigned exp-Golomb code.
    pub fn golomb(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > MAX_ZEROS {
                return None;
            }
        }
        Some(((1_u64 << zeros) - 1 + u64::from(self.unsigned(zeros)?)) as u32)
    }

    pub fn skip_golombs(&mut self, count: usize) -> Option<()> {
        (0..count).try_for_each(|_| self.golomb().map(drop))
    }

    pub fn signed_golomb(&mut self) -> Option<i64> {
        let code = i64::from(self.golomb()?);
        Some(if code % 2 == 1 {
            (code + 1) / 2
        } else {
            -(code / 2)
        })
    }
}
