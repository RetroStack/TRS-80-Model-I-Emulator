//! Just enough ZIP to get one file out of an archive.
//!
//! One catalogued operating system is distributed as a zip, and this reads the member
//! out of it. It is not a general archiver: it reads the **central directory** and
//! nothing else, supports stored and deflated members, and refuses everything else by
//! name rather than guessing.
//!
//! The central directory rather than the local headers, because a local header is
//! allowed to leave the sizes as zero and put them in a data descriptor *after* the
//! compressed bytes — so a reader that trusts local headers works on most archives and
//! silently truncates on the rest. The central directory always carries the real sizes.
//!
//! `flate2` is the only thing this needs, and it is already in the tree: `png` pulls it
//! in for the screenshot encoder, non-optionally, so this costs no new crates at all.

use anyhow::{bail, Context, Result};

const END_OF_CENTRAL_DIRECTORY: u32 = 0x0605_4b50;
const CENTRAL_FILE_HEADER: u32 = 0x0201_4b50;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    let s = b.get(at..at + 2).context("archive ends mid-field")?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let s = b.get(at..at + 4).context("archive ends mid-field")?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// The archive's own comment, which is where one of these carries its licence notice.
///
/// Without control characters other than line breaks and tabs: it is printed to a terminal,
/// where an escape sequence from a file off the internet could rewrite what was printed
/// before it.
pub fn comment(zip: &[u8]) -> Option<String> {
    let end = find_end(zip).ok()?;
    let len = u16_at(zip, end + 20).ok()? as usize;
    let text = zip.get(end + 22..end + 22 + len)?;
    let text = String::from_utf8_lossy(text);
    Some(
        text.chars()
            .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
            .collect(),
    )
}

/// Where the end-of-central-directory record starts.
fn find_end(zip: &[u8]) -> Result<usize> {
    // It is the last thing in the file, but a trailing comment may follow the fixed part,
    // so scan backwards for the signature.
    if zip.len() < 22 {
        bail!("not a zip archive: only {} bytes", zip.len());
    }
    let first = zip.len().saturating_sub(22 + u16::MAX as usize);
    for at in (first..=zip.len() - 22).rev() {
        if u32_at(zip, at)? == END_OF_CENTRAL_DIRECTORY {
            return Ok(at);
        }
    }
    bail!("not a zip archive: no end-of-central-directory record")
}

/// Extract one member by name, which is to be `size` bytes.
///
/// The size comes from the caller's catalogue, not the archive. A member the archive says is
/// any other size is refused before anything is inflated, and inflating stops a byte past it:
/// the archive's own figure, up to 4 GiB, sized a buffer before any of it was checked.
pub fn extract(zip: &[u8], want: &str, size: usize) -> Result<Vec<u8>> {
    let end = find_end(zip)?;
    let count = u16_at(zip, end + 10)? as usize;
    let mut at = u32_at(zip, end + 16)? as usize;

    let mut seen: Vec<String> = Vec::new();
    for _ in 0..count {
        if u32_at(zip, at)? != CENTRAL_FILE_HEADER {
            bail!("damaged archive: expected a central directory entry");
        }
        let method = u16_at(zip, at + 10)?;
        let compressed = u32_at(zip, at + 20)? as usize;
        let uncompressed = u32_at(zip, at + 24)? as usize;
        let name_len = u16_at(zip, at + 28)? as usize;
        let extra_len = u16_at(zip, at + 30)? as usize;
        let comment_len = u16_at(zip, at + 32)? as usize;
        let local = u32_at(zip, at + 42)? as usize;
        let name = String::from_utf8_lossy(
            zip.get(at + 46..at + 46 + name_len)
                .context("archive ends mid-name")?,
        )
        .into_owned();

        if name == want {
            if uncompressed != size {
                bail!(
                    "{name}: the archive says it is {uncompressed} bytes, and it should be {size}"
                );
            }
            return read_member(zip, local, method, compressed, uncompressed, &name);
        }
        seen.push(name);
        at += 46 + name_len + extra_len + comment_len;
    }
    bail!("{want} is not in the archive; it holds {}", seen.join(", "))
}

fn read_member(
    zip: &[u8],
    local: usize,
    method: u16,
    compressed: usize,
    uncompressed: usize,
    name: &str,
) -> Result<Vec<u8>> {
    // The local header's own name and extra lengths say where the data starts. Only
    // those two fields are trusted here; the sizes come from the central directory.
    let name_len = u16_at(zip, local + 26)? as usize;
    let extra_len = u16_at(zip, local + 28)? as usize;
    let start = local + 30 + name_len + extra_len;
    let data = zip
        .get(start..start + compressed)
        .with_context(|| format!("{name}: the archive ends mid-member"))?;

    let out = match method {
        STORED => data.to_vec(),
        DEFLATED => {
            use std::io::Read;
            let mut buf = Vec::with_capacity(uncompressed);
            // A byte past what was claimed is enough to know it is wrong, however much more
            // the stream would inflate to.
            flate2::read::DeflateDecoder::new(data)
                .take(uncompressed as u64 + 1)
                .read_to_end(&mut buf)
                .with_context(|| format!("{name}: cannot decompress"))?;
            buf
        }
        // Named rather than mis-decoded: a wrong guess here produces a plausible-looking
        // file that is not a disk.
        other => {
            bail!("{name}: compression method {other} is not supported, only stored and deflate")
        }
    };
    if out.len() != uncompressed {
        bail!(
            "{name}: expected {uncompressed} bytes and got {}",
            out.len()
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// Build an archive here rather than checking one in, so the test says what it means.
    fn archive(members: &[(&str, &[u8], u16)]) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        let mut central: Vec<u8> = Vec::new();
        let mut offsets: Vec<usize> = Vec::new();

        for (name, body, method) in members {
            offsets.push(out.len());
            let payload = match *method {
                STORED => body.to_vec(),
                DEFLATED => {
                    let mut e =
                        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
                    e.write_all(body).unwrap();
                    e.finish().unwrap()
                }
                _ => unreachable!(),
            };
            // Local header.
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&[0; 4]); // version, flags
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 8]); // time, date, crc
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&payload);

            let at = *offsets.last().unwrap();
            central.extend_from_slice(&CENTRAL_FILE_HEADER.to_le_bytes());
            central.extend_from_slice(&[0; 6]); // versions, flags
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 8]); // time, date, crc
            central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 8]); // extra, comment, disk, attrs
            central.extend_from_slice(&[0; 4]); // external attrs
            central.extend_from_slice(&(at as u32).to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }

        let dir_at = out.len();
        out.extend_from_slice(&central);
        out.extend_from_slice(&END_OF_CENTRAL_DIRECTORY.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // disk numbers
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(members.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&(dir_at as u32).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment length
        out
    }

    #[test]
    fn a_stored_member_comes_back_whole() {
        let body = vec![0xE5u8; 4096];
        let zip = archive(&[("disk.dsk", &body, STORED)]);
        assert_eq!(extract(&zip, "disk.dsk", body.len()).unwrap(), body);
    }

    #[test]
    fn a_deflated_member_comes_back_whole() {
        // Compressible, so the deflate path is really exercised.
        let body: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
        let zip = archive(&[("a.txt", b"first", STORED), ("disk.dsk", &body, DEFLATED)]);
        assert_eq!(extract(&zip, "disk.dsk", body.len()).unwrap(), body);
    }

    #[test]
    fn a_member_that_is_not_there_lists_what_is() {
        let zip = archive(&[("a.dsk", b"x", STORED), ("b.dsk", b"y", STORED)]);
        let e = extract(&zip, "c.dsk", 1).unwrap_err().to_string();
        assert!(e.contains("a.dsk") && e.contains("b.dsk"), "{e}");
    }

    #[test]
    fn a_truncated_archive_is_refused() {
        let body = vec![7u8; 2048];
        let zip = archive(&[("disk.dsk", &body, STORED)]);
        let cut = &zip[..zip.len() / 2];
        assert!(extract(cut, "disk.dsk", 2048).is_err());
        assert!(extract(b"not a zip at all", "disk.dsk", 1).is_err());
    }

    /// A member that claims another size than the catalogue's is refused before anything is
    /// inflated: the claim, up to 4 GiB, sized the buffer before any check.
    #[test]
    fn a_member_of_another_size_is_refused_unread() {
        let body = vec![0xE5u8; 4096];
        let mut zip = archive(&[("disk.dsk", &body, DEFLATED)]);
        let end = find_end(&zip).unwrap();
        let dir = u32_at(&zip, end + 16).unwrap() as usize;
        zip[dir + 24..dir + 28].copy_from_slice(&u32::MAX.to_le_bytes());
        let e = extract(&zip, "disk.dsk", 4096).unwrap_err().to_string();
        assert!(e.contains("4294967295") && e.contains("4096"), "{e}");
    }

    /// A stream that inflates past what its member claims is stopped a byte past the claim.
    #[test]
    fn a_member_that_inflates_past_its_claim_is_refused() {
        let body = vec![0u8; 1 << 20];
        let mut zip = archive(&[("disk.dsk", &body, DEFLATED)]);
        let end = find_end(&zip).unwrap();
        let dir = u32_at(&zip, end + 16).unwrap() as usize;
        zip[dir + 24..dir + 28].copy_from_slice(&100u32.to_le_bytes());
        let e = extract(&zip, "disk.dsk", 100).unwrap_err().to_string();
        assert!(e.contains("expected 100 bytes and got 101"), "{e}");
    }

    /// The comment, printed to a terminal, keeps its line breaks and loses its escapes.
    #[test]
    fn a_comment_is_printed_without_its_control_characters() {
        let mut zip = archive(&[("disk.dsk", b"body", STORED)]);
        let text = b"Licence:\n\tshare it\x1b[2J\x07 freely";
        let n = zip.len();
        zip[n - 2..].copy_from_slice(&(text.len() as u16).to_le_bytes());
        zip.extend_from_slice(text);
        assert_eq!(
            comment(&zip).as_deref(),
            Some("Licence:\n\tshare it[2J freely")
        );
    }

    /// An unsupported method is named, not mis-decoded into a plausible wrong file.
    #[test]
    fn an_unsupported_compression_method_says_so() {
        let mut zip = archive(&[("disk.dsk", b"body", STORED)]);
        // Rewrite the method in the central directory entry: bzip2 is 12.
        let end = find_end(&zip).unwrap();
        let dir = u32_at(&zip, end + 16).unwrap() as usize;
        zip[dir + 10..dir + 12].copy_from_slice(&12u16.to_le_bytes());

        let e = extract(&zip, "disk.dsk", 4).unwrap_err().to_string();
        assert!(e.contains("12"), "{e}");
        assert!(e.contains("not supported"), "{e}");
    }
}
