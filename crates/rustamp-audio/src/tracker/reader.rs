//! A bounds-checked cursor over a module file.
//!
//! Module files are decades old, frequently truncated, and occasionally
//! deliberately malformed. Every read here returns a `Result` rather than
//! panicking, so a bad file becomes an error message rather than a crash.

/// What went wrong reading a module.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The file ended before the structure did.
    Truncated { needed: usize, available: usize },
    /// The file is not the format we were asked to read.
    NotThisFormat,
    /// Structurally valid but nonsensical, e.g. zero channels.
    Invalid(&'static str),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Truncated { needed, available } => {
                write!(
                    f,
                    "file ends early: wanted {needed} more bytes, {available} left"
                )
            }
            ReadError::NotThisFormat => write!(f, "not this format"),
            ReadError::Invalid(what) => write!(f, "malformed module: {what}"),
        }
    }
}

impl std::error::Error for ReadError {}

pub type Result<T> = core::result::Result<T, ReadError>;

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn is_at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    /// Move to an absolute offset. Seeking past the end is an error rather
    /// than something to discover on the next read.
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.data.len() {
            return Err(ReadError::Truncated {
                needed: pos - self.data.len(),
                available: 0,
            });
        }
        self.pos = pos;
        Ok(())
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.take(n).map(|_| ())
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(ReadError::Truncated {
                needed: n,
                available: self.remaining(),
            });
        }
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    /// Read up to `n` bytes, returning fewer at end of file.
    ///
    /// Sample data is routinely a few bytes short of what the header claims;
    /// truncating the sample is better than refusing the whole file.
    pub fn take_available(&mut self, n: usize) -> &'a [u8] {
        let n = n.min(self.remaining());
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        slice
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn u16le(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn i16le(&mut self) -> Result<i16> {
        Ok(self.u16le()? as i16)
    }

    pub fn u32le(&mut self) -> Result<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Read a fixed-width name, trimming padding and control characters.
    pub fn name(&mut self, len: usize) -> Result<String> {
        let bytes = self.take(len)?;
        Ok(decode_name(bytes))
    }
}

/// Turn a fixed-width, code-page-437 name field into a string.
pub fn decode_name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    bytes[..end]
        .iter()
        // These names predate Unicode; Latin-1 is close enough for the ASCII
        // that virtually all of them actually contain.
        .map(|b| if *b >= 0x20 { *b as char } else { ' ' })
        .collect::<String>()
        .trim_end()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_integers_in_little_endian() {
        let data = [0x01, 0x02, 0x03, 0x04, 0xFF];
        let mut r = Reader::new(&data);
        assert_eq!(r.u16le().unwrap(), 0x0201);
        assert_eq!(r.u16le().unwrap(), 0x0403);
        assert_eq!(r.i8().unwrap(), -1);
        assert!(r.is_at_end());
    }

    #[test]
    fn reading_past_the_end_reports_how_short_it_was() {
        let data = [1u8, 2];
        let mut r = Reader::new(&data);
        assert_eq!(
            r.u32le(),
            Err(ReadError::Truncated {
                needed: 4,
                available: 2
            })
        );
        // A failed read leaves the position alone.
        assert_eq!(r.position(), 0);
    }

    #[test]
    fn take_available_returns_a_short_slice_at_the_end() {
        let data = [1u8, 2, 3];
        let mut r = Reader::new(&data);
        assert_eq!(r.take_available(10), &[1, 2, 3]);
        assert!(r.is_at_end());
        assert_eq!(r.take_available(4), &[] as &[u8]);
    }

    #[test]
    fn seeking_past_the_end_is_an_error() {
        let data = [1u8, 2, 3];
        let mut r = Reader::new(&data);
        assert!(r.seek(3).is_ok(), "seeking to the end is fine");
        assert!(r.seek(4).is_err());
    }

    #[test]
    fn names_stop_at_a_nul_and_lose_their_padding() {
        assert_eq!(decode_name(b"square\0\0\0"), "square");
        assert_eq!(decode_name(b"padded   "), "padded");
        assert_eq!(decode_name(b"\0"), "");
    }

    #[test]
    fn control_characters_in_names_become_spaces() {
        assert_eq!(decode_name(b"a\x01b"), "a b");
    }

    #[test]
    fn a_name_field_advances_by_its_full_width() {
        let data = b"name\0\0\0\0rest";
        let mut r = Reader::new(data);
        assert_eq!(r.name(8).unwrap(), "name");
        assert_eq!(r.take(4).unwrap(), b"rest");
    }
}
