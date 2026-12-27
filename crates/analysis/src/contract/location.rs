//! Coordinates are zero-based; CRLF is a single line boundary.
//! File identity comes from the host's versioned file dictionary.
use std::ops::Range;
use triai_core::package::{Nat, Row, identity_key};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Byte,
    Utf16,
    Scalar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Encoding,
    Length,
    Position,
    Version,
    Role,
}

pub struct File<'a> {
    id: Nat,
    text: &'a str,
    starts: Vec<usize>,
}

impl<'a> File<'a> {
    pub fn new(id: Nat, bytes: &'a [u8], expected_size: &Nat) -> Result<Self, Invalid> {
        if *expected_size != Nat::from(bytes.len() as u64) {
            return Err(Invalid::Length);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| Invalid::Encoding)?;
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(idx, _)| idx + 1))
            .collect();
        Ok(Self { id, text, starts })
    }
    fn line(&self, line: usize) -> Result<(usize, &str), Invalid> {
        let start = *self.starts.get(line).ok_or(Invalid::Position)?;
        let end = match self.starts.get(line + 1) {
            Some(&n) if self.text.as_bytes()[start..n].ends_with(b"\r\n") => n - 2,
            Some(&n) => n - 1,
            None => self.text.len(),
        };
        Ok((start, &self.text[start..end]))
    }
    pub fn offset(&self, point: Point, unit: Unit) -> Result<usize, Invalid> {
        let (start, line) = self.line(point.line)?;
        if unit == Unit::Byte {
            return line
                .is_char_boundary(point.column)
                .then(|| start + point.column)
                .ok_or(Invalid::Position);
        }
        let mut remaining = point.column;
        for (byte, c) in line.char_indices() {
            if remaining == 0 {
                return Ok(start + byte);
            }
            remaining = remaining
                .checked_sub(if unit == Unit::Utf16 {
                    c.len_utf16()
                } else {
                    1
                })
                .ok_or(Invalid::Position)?;
        }
        (remaining == 0)
            .then_some(start + line.len())
            .ok_or(Invalid::Position)
    }
    pub fn point(&self, offset: usize, unit: Unit) -> Result<Point, Invalid> {
        let line = self.starts.partition_point(|&s| s <= offset) - 1;
        let (start, text) = self.line(line)?;
        let prefix = text.get(..offset - start).ok_or(Invalid::Position)?;
        let column = match unit {
            Unit::Byte => prefix.len(),
            Unit::Utf16 => prefix.encode_utf16().count(),
            Unit::Scalar => prefix.chars().count(),
        };
        Ok(Point { line, column })
    }
    /// Return both the canonical dictionary key and the corresponding R04 input.
    pub fn occurrence(
        &self,
        file: &Nat,
        pos: Nat,
        span: Range<usize>,
        role: &str,
        ordinal: u64,
    ) -> Result<(String, Row), Invalid> {
        if file != &self.id {
            return Err(Invalid::Version);
        }
        if role.is_empty() {
            return Err(Invalid::Role);
        }
        if span.start > span.end {
            return Err(Invalid::Position);
        }
        self.point(span.start, Unit::Byte)?;
        self.point(span.end, Unit::Byte)?;
        let key = identity_key(&[
            file.to_string(),
            span.start.to_string(),
            span.end.to_string(),
            role.to_owned(),
            ordinal.to_string(),
        ]);
        Ok((
            key,
            (
                "rangeAt".into(),
                vec![
                    pos,
                    file.clone(),
                    (span.start as u64).into(),
                    (span.end as u64).into(),
                ],
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_units_and_crlf() {
        let bytes = "蜜🐝\r\ncall\n".as_bytes();
        let f = File::new(1.into(), bytes, &(bytes.len() as u64).into()).unwrap();
        for unit in [Unit::Utf16, Unit::Byte, Unit::Scalar] {
            for n in [0, 3, 7, 9, 10, 11, 12, 13, 14] {
                assert_eq!(f.offset(f.point(n, unit).unwrap(), unit), Ok(n));
            }
            for bad in [1, 4, 8, 15, usize::MAX] {
                assert_eq!(f.point(bad, unit), Err(Invalid::Position))
            }
        }
        assert_eq!(
            f.offset(Point { line: 0, column: 2 }, Unit::Utf16),
            Err(Invalid::Position)
        );
        assert_eq!(f.offset(Point { line: 0, column: 3 }, Unit::Utf16), Ok(7));
        assert_eq!(f.offset(Point { line: 0, column: 2 }, Unit::Scalar), Ok(7));
        assert_eq!(f.point(9, Unit::Byte), Ok(Point { line: 1, column: 0 }));
    }
    #[test]
    fn source_versions_and_ranges() {
        let bytes = include_bytes!("../../../../fixtures/languages/cangjie/before.cj");
        let file = File::new(303.into(), bytes, &146.into()).unwrap();
        let occ = |id: u64, span: Range<usize>, ordinal| {
            file.occurrence(&id.into(), 400.into(), span, "ref", ordinal)
        };
        let (key, row) = occ(303, 133..139, 0).unwrap();
        assert_eq!(
            row,
            (
                "rangeAt".to_owned(),
                vec![400.into(), 303.into(), 133.into(), 139.into()]
            )
        );
        assert_ne!(key, occ(303, 133..139, 1).unwrap().0);
        assert_eq!(occ(304, 133..139, 0), Err(Invalid::Version));
        assert_eq!(occ(303, 138..147, 0), Err(Invalid::Position));
        assert!(matches!(
            File::new(303.into(), bytes, &145.into()),
            Err(Invalid::Length)
        ));
        assert!(matches!(
            File::new(303.into(), &[255], &1.into()),
            Err(Invalid::Encoding)
        ));
    }
}
