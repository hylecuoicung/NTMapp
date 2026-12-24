//! NTMapp: the date in an exported MPEG-4 or QuickTime file (upstream issue #6194). The pinned
//! craft-media leaves it 0, which means the start of 1904, and some apps refuse a file that old.
//! craft-libs #4998 lets the writer be given the date: once the pin has it, use that and drop this.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::ops::Range;

use filmcraft_isobmff::boxes::BoxHeader;

/// From the start of 1904, which these files count from, to that of 1970.
const SECONDS_FROM_1904_TO_1970: u64 = 2_082_844_800;

/// Write `date`, in seconds since 1970 (UTC), into the finished `file` as the day it was made and
/// last changed: of the movie, of each track and of the track's media.
pub(crate) fn write_date<F: Read + Write + Seek>(file: &mut F, date: u64) -> io::Result<()> {
    let end = file.seek(SeekFrom::End(0))?;
    date_boxes(file, 0..end, date.saturating_add(SECONDS_FROM_1904_TO_1970))
}

fn date_boxes<F: Read + Write + Seek>(file: &mut F, range: Range<u64>, date: u64) -> io::Result<()> {
    let mut at = range.start;
    while at < range.end {
        file.seek(SeekFrom::Start(at))?;
        let mut start = Vec::new();
        Read::take(&mut *file, BoxHeader::MAX_LEN as u64).read_to_end(&mut start)?;
        let head = BoxHeader::parse(&start).map_err(io::Error::other)?;
        let end = head.size.map_or(range.end, |size| at.saturating_add(size).min(range.end));
        let payload = at.saturating_add(head.header_len);
        match &head.kind.0 {
            b"moov" | b"trak" | b"mdia" => date_boxes(file, payload..end, date)?,
            b"mvhd" | b"tkhd" | b"mdhd" => {
                // a version and three bytes of flags, then the two dates: 64-bit ones in a movie too
                // long for version 0, whose 32-bit ones end in 2040 (0, as it was, after that)
                let dates = match start.get(head.header_len as usize) {
                    Some(0) => [u32::try_from(date).unwrap_or(0).to_be_bytes(); 2].concat(),
                    _ => [date.to_be_bytes(); 2].concat(),
                };
                file.seek(SeekFrom::Start(payload.saturating_add(4)))?;
                file.write_all(&dates)?;
            }
            _ => {}
        }
        at = end;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No test exports a movie long enough for the wider dates.
    #[test]
    fn a_very_long_movie_holds_wider_dates() {
        let boxed = |kind: &[u8; 4], payload: &[u8]| [&(payload.len() as u32 + 8).to_be_bytes()[..], kind, payload].concat();
        let movie = |version: u8| boxed(b"moov", &boxed(b"mvhd", &[&[version, 0, 0, 0][..], &[0xEE; 20]].concat()));
        for (version, dates) in [(0, [0x7C, 0x25, 0xB0, 0x81].repeat(2)), (1, [0, 0, 0, 0, 0x7C, 0x25, 0xB0, 0x81].repeat(2))] {
            let mut file = io::Cursor::new(movie(version));
            write_date(&mut file, 1).unwrap();
            let mut expected = movie(version);
            expected[20..20 + dates.len()].copy_from_slice(&dates);
            assert_eq!(file.into_inner(), expected, "version {version}");
        }
    }
}
