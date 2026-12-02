use ropey::Rope;
use std::{
    fs,
    io::{Read, Write},
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}
impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
        }
    }
}

#[derive(Clone)]
struct Edit {
    start: usize,
    removed: String,
    inserted: String,
    before: u64,
    after: u64,
}

#[derive(Clone)]
pub struct Document {
    pub path: Option<PathBuf>,
    pub encoding: Encoding,
    pub text: Rope,
    fingerprint: Option<blake3::Hash>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
    history_bytes: usize,
    state: u64,
    saved: u64,
    serial: u64,
    pub revision: u64,
}

impl Document {
    pub fn new(text: &str) -> Self {
        Self {
            path: None,
            encoding: Encoding::Utf8,
            text: Rope::from_str(text),
            fingerprint: None,
            undo: Vec::new(),
            redo: Vec::new(),
            history_bytes: 0,
            state: 0,
            saved: 0,
            serial: 0,
            revision: 0,
        }
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        let path = path
            .canonicalize()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        const LIMIT: u64 = 256 * 1024 * 1024;
        let file = fs::File::open(&path).map_err(|e| e.to_string())?;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("Text comparison requires a regular file".into());
        }
        if metadata.len() > LIMIT {
            return Err("Text files are limited to 256 MiB each to bound memory use. Folder content verification supports larger files.".into());
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > LIMIT {
            return Err("File grew beyond the 256 MiB text limit while reading".into());
        }
        let (text, encoding) = decode(&bytes)?;
        let mut document = Self::new(&text);
        document.path = Some(path);
        document.encoding = encoding;
        document.fingerprint = Some(blake3::hash(&bytes));
        Ok(document)
    }
    pub fn dirty(&self) -> bool {
        self.state != self.saved
    }
    pub fn mark_unsaved(&mut self) {
        self.serial += 1;
        self.state = self.serial;
    }
    pub fn recovery(&self) -> crate::recovery::Snapshot {
        crate::recovery::Snapshot {
            path: self.path.clone(),
            encoding: self.encoding,
            text: self.text.clone(),
            fingerprint: self.fingerprint.map(|hash| *hash.as_bytes()),
        }
    }
    pub fn restore(record: crate::recovery::Record) -> Self {
        let mut doc = Self::new(&record.text);
        doc.path = record.path;
        doc.encoding = record.encoding;
        doc.fingerprint = record.fingerprint.map(blake3::Hash::from_bytes);
        doc.mark_unsaved();
        doc
    }
    pub fn content(&self) -> String {
        self.text.to_string()
    }
    pub fn replace_bytes(&mut self, range: Range<usize>, inserted: &str) -> Result<(), String> {
        if range.start > range.end || range.end > self.text.len_bytes() {
            return Err("Invalid edit range".into());
        }
        let start = self
            .text
            .try_byte_to_char(range.start)
            .map_err(|e| e.to_string())?;
        let end = self
            .text
            .try_byte_to_char(range.end)
            .map_err(|e| e.to_string())?;
        if self.text.char_to_byte(start) != range.start || self.text.char_to_byte(end) != range.end
        {
            return Err("Edit splits a Unicode character".into());
        }
        let removed = self.text.slice(start..end).to_string();
        if removed == inserted {
            return Ok(());
        }
        self.serial += 1;
        let edit = Edit {
            start,
            removed,
            inserted: inserted.into(),
            before: self.state,
            after: self.serial,
        };
        self.text.remove(start..end);
        self.text.insert(start, inserted);
        self.state = edit.after;
        self.revision += 1;
        self.redo.clear();
        self.history_bytes += edit.removed.len() + edit.inserted.len();
        self.undo.push(edit);
        while self.undo.len() > 1
            && (self.undo.len() > 256 || self.history_bytes > 16 * 1024 * 1024)
        {
            let old = self.undo.remove(0);
            self.history_bytes -= old.removed.len() + old.inserted.len();
        }
        Ok(())
    }
    pub fn replace_all(&mut self, text: &str) -> Result<(), String> {
        self.replace_bytes(0..self.text.len_bytes(), text)
    }
    pub fn undo(&mut self) -> bool {
        self.undo_cursor().is_some()
    }
    pub fn undo_cursor(&mut self) -> Option<usize> {
        let edit = self.undo.pop()?;
        self.text
            .remove(edit.start..edit.start + edit.inserted.chars().count());
        self.text.insert(edit.start, &edit.removed);
        self.history_bytes -= edit.removed.len() + edit.inserted.len();
        self.state = edit.before;
        self.revision += 1;
        let cursor = self
            .text
            .char_to_byte(edit.start + edit.removed.chars().count());
        self.redo.push(edit);
        Some(cursor)
    }
    pub fn redo(&mut self) -> bool {
        self.redo_cursor().is_some()
    }
    pub fn redo_cursor(&mut self) -> Option<usize> {
        let edit = self.redo.pop()?;
        self.text
            .remove(edit.start..edit.start + edit.removed.chars().count());
        self.text.insert(edit.start, &edit.inserted);
        self.history_bytes += edit.removed.len() + edit.inserted.len();
        self.state = edit.after;
        self.revision += 1;
        let cursor = self
            .text
            .char_to_byte(edit.start + edit.inserted.chars().count());
        self.undo.push(edit);
        Some(cursor)
    }
    pub fn save(&mut self) -> Result<(), String> {
        let path = self.path.clone().ok_or("Choose an output path first")?;
        self.write_checked(&path, self.fingerprint)
    }
    /// Caller must explicitly authorize replacing an existing destination.
    pub fn save_as(&mut self, path: &Path) -> Result<(), String> {
        let expected = if path.exists() {
            Some(blake3::hash(&fs::read(path).map_err(|e| e.to_string())?))
        } else {
            None
        };
        self.write_checked(path, expected)
    }
    fn write_checked(&mut self, path: &Path, expected: Option<blake3::Hash>) -> Result<(), String> {
        let current = match fs::read(path) {
            Ok(bytes) => Some(blake3::hash(&bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        if current != expected {
            return Err("File changed on disk. Reopen it or save to another path.".into());
        }
        let bytes = encode(&self.content(), self.encoding);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        if let Ok(metadata) = fs::metadata(path) {
            temporary
                .as_file()
                .set_permissions(metadata.permissions())
                .map_err(|e| e.to_string())?;
        }
        temporary.write_all(&bytes).map_err(|e| e.to_string())?;
        temporary.as_file().sync_all().map_err(|e| e.to_string())?;
        // Recheck immediately before replacement; a filesystem-wide lock is not claimed.
        let latest = match fs::read(path) {
            Ok(b) => Some(blake3::hash(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        if latest != expected {
            return Err("File changed while saving; original was preserved.".into());
        }
        temporary.persist(path).map_err(|e| e.to_string())?;
        self.path = Some(path.to_path_buf());
        self.fingerprint = Some(blake3::hash(&bytes));
        self.saved = self.state;
        Ok(())
    }
    pub fn line_ending(&self) -> &'static str {
        let text = self.content();
        let crlf = text.as_bytes().windows(2).filter(|w| *w == b"\r\n").count();
        let lf = text.bytes().filter(|b| *b == b'\n').count();
        if crlf > 0 && crlf < lf {
            "Mixed"
        } else if crlf > 0 {
            "CRLF"
        } else {
            "LF"
        }
    }
}

pub fn decode(bytes: &[u8]) -> Result<(String, Encoding), String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        if !bytes.len().is_multiple_of(2) {
            return Err("Truncated UTF-16 file".into());
        }
        let little = bytes[0] == 0xff;
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| {
                if little {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect();
        let text =
            String::from_utf16(&units).map_err(|_| "Invalid UTF-16; refusing lossy decoding")?;
        return Ok((
            text,
            if little {
                Encoding::Utf16Le
            } else {
                Encoding::Utf16Be
            },
        ));
    }
    let (body, encoding) = if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        (&bytes[3..], Encoding::Utf8Bom)
    } else {
        (bytes, Encoding::Utf8)
    };
    if body.contains(&0) {
        return Err("Binary file: text comparison is unavailable".into());
    }
    let text = std::str::from_utf8(body).map_err(|_| "Unsupported encoding. Convert to UTF-8 or UTF-16 first; no lossy conversion was performed.")?;
    Ok((text.into(), encoding))
}
pub fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let mut bytes = if encoding == Encoding::Utf16Le {
                vec![0xff, 0xfe]
            } else {
                vec![0xfe, 0xff]
            };
            for unit in text.encode_utf16() {
                bytes.extend(if encoding == Encoding::Utf16Le {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            bytes
        }
    }
}
