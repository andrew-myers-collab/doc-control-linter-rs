//! Read entries of a zip archive (stored or DEFLATE). Enough for .docx packages.
//! Error texts follow the Python `zipfile` names, so DC090 messages look the same.

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub comp_size: usize,
    pub offset: usize,
}

fn u16_at(d: &[u8], p: usize) -> Option<u16> {
    let s = d.get(p..p + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(d: &[u8], p: usize) -> Option<u32> {
    let s = d.get(p..p + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn not_zip() -> String {
    "BadZipFile: File is not a zip file".to_string()
}

fn truncated() -> String {
    "BadZipFile: Truncated central directory".to_string()
}

/// List the entries from the central directory.
pub fn entries(data: &[u8]) -> Result<Vec<Entry>, String> {
    if data.len() < 22 {
        return Err(not_zip());
    }
    let lowest = data.len().saturating_sub(22 + 65535);
    let mut pos = data.len() - 22;
    loop {
        if u32_at(data, pos) == Some(0x0605_4b50) {
            break;
        }
        if pos == lowest {
            return Err(not_zip());
        }
        pos -= 1;
    }
    let count = u16_at(data, pos + 10).ok_or_else(not_zip)? as usize;
    let mut p = u32_at(data, pos + 16).ok_or_else(not_zip)? as usize;
    let mut out = Vec::new();
    for _ in 0..count {
        if u32_at(data, p) != Some(0x0201_4b50) {
            return Err("BadZipFile: Bad magic number for central directory".to_string());
        }
        let method = u16_at(data, p + 10).ok_or_else(truncated)?;
        let comp_size = u32_at(data, p + 20).ok_or_else(truncated)? as usize;
        let name_len = u16_at(data, p + 28).ok_or_else(truncated)? as usize;
        let extra_len = u16_at(data, p + 30).ok_or_else(truncated)? as usize;
        let comment_len = u16_at(data, p + 32).ok_or_else(truncated)? as usize;
        let offset = u32_at(data, p + 42).ok_or_else(truncated)? as usize;
        let name_bytes = data.get(p + 46..p + 46 + name_len).ok_or_else(truncated)?;
        let name = String::from_utf8_lossy(name_bytes).into_owned();
        out.push(Entry { name, method, comp_size, offset });
        p += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

/// Index of the last entry with this name (Python zipfile keeps the last one).
pub fn find(entries: &[Entry], name: &str) -> Option<usize> {
    entries.iter().rposition(|e| e.name == name)
}

/// Return the uncompressed bytes of one entry.
pub fn read(data: &[u8], e: &Entry) -> Result<Vec<u8>, String> {
    if u32_at(data, e.offset) != Some(0x0403_4b50) {
        return Err("BadZipFile: Bad magic number for file header".to_string());
    }
    let name_len = u16_at(data, e.offset + 26).ok_or_else(truncated)? as usize;
    let extra_len = u16_at(data, e.offset + 28).ok_or_else(truncated)? as usize;
    let start = e.offset + 30 + name_len + extra_len;
    let raw = match data.get(start..start + e.comp_size) {
        Some(r) => r,
        None => return Err("EOFError: truncated zip entry".to_string()),
    };
    match e.method {
        0 => Ok(raw.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec(raw).map_err(|err| format!("zlib.error: {:?}", err)),
        _ => Err("NotImplementedError: That compression method is not supported".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn sample(name: &str) -> Vec<u8> {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("samples").join(name);
        std::fs::read(p).unwrap()
    }

    #[test]
    fn reads_deflated_docx_entries() {
        let data = sample("docs/WI-2002.docx");
        let list = entries(&data).unwrap();
        let i = find(&list, "word/document.xml").unwrap();
        let xml = String::from_utf8(read(&data, &list[i]).unwrap()).unwrap();
        assert!(xml.contains("Demo Pallet Labeling"));
        assert!(find(&list, "word/comments.xml").is_none());
    }

    #[test]
    fn rejects_non_zip_bytes() {
        assert_eq!(entries(b"this is not a zip file\n").unwrap_err(), not_zip());
        assert_eq!(entries(b"").unwrap_err(), not_zip());
    }
}
