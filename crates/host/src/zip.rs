//! A zip file written by hand: every entry deflated, names in UTF-8. It is what "Export everything" hands over;
//! nothing in the app reads one back.

use std::io::Write;

use flate2::{write::DeflateEncoder, Compression, Crc};

/// The most entries a zip without the 64-bit extension holds.
const MOST: usize = 65_535;

/// The bytes of a zip holding `entries` (name with `/` between folders, content), each stamped `(year, month, day,
/// hour, minute)`.
pub fn pack(entries: &[(String, Vec<u8>)], when: (i64, i64, i64, i64, i64)) -> std::io::Result<Vec<u8>> {
    let bad = |m: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, m.to_string());
    if entries.len() > MOST { return Err(bad("too many files for one zip")); }
    let (y, mo, d, hh, mm) = when;
    let time = ((hh as u16) << 11) | ((mm as u16) << 5);
    let date = (((y - 1980).clamp(0, 127) as u16) << 9) | ((mo as u16) << 5) | d as u16;
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for (name, bytes) in entries {
        if name.len() > u16::MAX as usize || bytes.len() > u32::MAX as usize { return Err(bad("a file is too large for the zip")); }
        let mut crc = Crc::new();
        crc.update(bytes);
        let mut z = DeflateEncoder::new(Vec::new(), Compression::default());
        z.write_all(bytes)?;
        let packed = z.finish()?;
        let at = out.len() as u32;
        // what both headers share: version needed, flags (names are UTF-8), deflate, time, date, sum, sizes, name length
        let mut head = Vec::with_capacity(26);
        for x in [20u16, 0x0800, 8, time, date] { head.extend_from_slice(&x.to_le_bytes()); }
        for x in [crc.sum(), packed.len() as u32, bytes.len() as u32] { head.extend_from_slice(&x.to_le_bytes()); }
        head.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&head);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        dir.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        dir.extend_from_slice(&20u16.to_le_bytes());
        dir.extend_from_slice(&head);
        // no extra field, no comment, disk 0, no attributes inside, a plain file outside, where its header is
        for x in [0u16, 0, 0, 0] { dir.extend_from_slice(&x.to_le_bytes()); }
        dir.extend_from_slice(&0u32.to_le_bytes());
        dir.extend_from_slice(&at.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
    }
    if out.len() + dir.len() > u32::MAX as usize { return Err(bad("too much for one zip")); }
    let (at, n) = (out.len() as u32, entries.len() as u16);
    out.extend_from_slice(&dir);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    for x in [0u16, 0, n, n] { out.extend_from_slice(&x.to_le_bytes()); }
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn u16_at(b: &[u8], i: usize) -> usize { u16::from_le_bytes([b[i], b[i + 1]]) as usize }
    fn u32_at(b: &[u8], i: usize) -> usize { u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize }

    /// Read a zip the way an unpacker does: the end record, the directory, then each file where the directory says.
    fn unpack(z: &[u8]) -> Vec<(String, Vec<u8>)> {
        let end = z.len() - 22;
        assert_eq!(u32_at(z, end), 0x0605_4b50);
        let (n, mut p) = (u16_at(z, end + 10), u32_at(z, end + 16));
        assert_eq!(p + u32_at(z, end + 12), end, "the directory ends where the end record begins");
        let mut out = Vec::new();
        for _ in 0..n {
            assert_eq!(u32_at(z, p), 0x0201_4b50);
            let (sum, packed, size, len, at) = (u32_at(z, p + 16), u32_at(z, p + 20), u32_at(z, p + 24), u16_at(z, p + 28), u32_at(z, p + 42));
            let name = String::from_utf8(z[p + 46..p + 46 + len].to_vec()).unwrap();
            assert_eq!(u32_at(z, at), 0x0403_4b50);
            assert_eq!(&z[at + 30..at + 30 + len], name.as_bytes(), "both headers name the file");
            let data = &z[at + 30 + len + u16_at(z, at + 28)..][..packed];
            let mut bytes = Vec::new();
            flate2::read::DeflateDecoder::new(data).read_to_end(&mut bytes).unwrap();
            let mut crc = Crc::new();
            crc.update(&bytes);
            assert_eq!((bytes.len(), crc.sum() as usize), (size, sum));
            out.push((name, bytes));
            p += 46 + len;
        }
        out
    }

    #[test]
    fn what_goes_in_comes_out() {
        let files = vec![
            ("bots/ma_cross.py".to_string(), b"class MaCross:\n    pass\n".repeat(40)),
            ("tests/index.json".to_string(), b"[]".to_vec()),
            ("empty.txt".to_string(), Vec::new()),
            ("bots/\u{1ed5}n.py".to_string(), vec![7u8; 100_000]),
        ];
        let z = pack(&files, (2026, 12, 12, 9, 30)).unwrap();
        assert_eq!(unpack(&z), files);
        assert!(z.len() < 3_000, "the entries are deflated: {} bytes", z.len());
        // 12 Dec 2026 09:30 in the directory
        let dir = u32_at(&z, z.len() - 6);
        assert_eq!((u16_at(&z, dir + 12), u16_at(&z, dir + 14)), ((9 << 11) | (30 << 5), (46 << 9) | (12 << 5) | 12));
        assert_eq!(unpack(&pack(&[], (2026, 1, 1, 0, 0)).unwrap()), Vec::new());
    }
}
