//! The package: an uncompressed ustar archive whose bytes depend on the files only.
//!
//! These bytes are frozen. If they changed, every published package would seem to have changed.

/// The largest package, bytes.
pub const PACKAGE_MAX: usize = 1536 * 1024;
const BLOCK: usize = 512;
const LAST: &str = "APP.CFG";

/// Packs the `files` of the app `id`. They are sorted here: ascending by name, with `APP.CFG` last.
/// The names are 8.3 names, as [`crate::app::App`] has checked.
pub fn write(id: &str, files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut sorted: Vec<_> = files.iter().collect();
    sorted.sort_unstable_by_key(|(name, _)| (name == LAST, name.as_bytes()));
    let mut out = Vec::new();
    for (name, data) in sorted {
        out.extend_from_slice(&header(&format!("APPS/{id}/{name}"), data.len()));
        out.extend_from_slice(data);
        out.resize(out.len().next_multiple_of(BLOCK), 0);
    }
    out.resize(out.len() + 2 * BLOCK, 0);
    out
}

fn header(path: &str, size: usize) -> [u8; BLOCK] {
    let mut h = [0; BLOCK];
    let mut put = |at: usize, bytes: &[u8]| h[at..at + bytes.len()].copy_from_slice(bytes);
    put(0, path.as_bytes());
    put(100, b"0000644\0");
    put(108, b"0000000\0");
    put(116, b"0000000\0");
    put(124, format!("{size:011o}\0").as_bytes());
    put(136, b"00000000000\0");
    // The checksum counts its own field as spaces.
    put(148, b"        ");
    put(156, b"0");
    put(257, b"ustar\x0000");
    put(329, b"0000000\0");
    put(337, b"0000000\0");
    let sum: u32 = h.iter().map(|b| u32::from(*b)).sum();
    h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    h
}

/// The files of a package of the app `id`, in its order. `None` unless [`write`] makes exactly these
/// bytes from them, so nothing can hide in a header or behind the end.
pub fn read(id: &str, tar: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    if tar.len() > PACKAGE_MAX {
        return None;
    }
    let folder = format!("APPS/{id}/");
    let mut files = Vec::new();
    let mut rest = tar;
    loop {
        let (head, tail) = rest.split_at_checked(BLOCK)?;
        if head[0] == 0 {
            break;
        }
        let path = head[..100].split(|b| *b == 0).next()?;
        let name = str::from_utf8(path).ok()?.strip_prefix(&folder)?;
        let size = usize::from_str_radix(str::from_utf8(&head[124..135]).ok()?, 8).ok()?;
        let (data, _) = tail.split_at_checked(size)?;
        files.push((name.to_owned(), data.to_vec()));
        rest = tail.get(size.next_multiple_of(BLOCK)..)?;
    }
    (write(id, &files) == tar).then_some(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<(String, Vec<u8>)> {
        [
            ("APP.CFG", 5),
            ("Z.LUA", 512),
            ("A.BIN", 0),
            ("MAIN.LUA", 513),
        ]
        .map(|(n, len)| (n.to_owned(), vec![b'x'; len]))
        .into()
    }

    #[test]
    fn sorted_with_the_description_last_and_read_back() {
        let tar = write("T", &files());
        // Four headers, 1 + 2 + 1 blocks of data, two at the end.
        assert_eq!(tar.len(), (4 + 4 + 2) * 512);
        let back = read("T", &tar).unwrap();
        let names: Vec<_> = back.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, ["A.BIN", "MAIN.LUA", "Z.LUA", "APP.CFG"]);
        let mut reversed = files();
        reversed.reverse();
        assert_eq!(write("T", &reversed), tar);
    }

    #[test]
    fn only_its_own_bytes_are_read() {
        let tar = write("T", &files());
        assert!(read("U", &tar).is_none());
        assert!(read("T", &tar[..tar.len() - 512]).is_none());
        assert!(read("T", &[&tar[..], &[0; 512]].concat()).is_none());
        assert!(read("T", b"").is_none());
        // A mode, a size, the padding and the end.
        for at in [104, 130, 3 * 512 + 513, tar.len() - 1] {
            let mut bad = tar.clone();
            bad[at] ^= 1;
            assert!(read("T", &bad).is_none(), "byte {at}");
        }
    }
}
