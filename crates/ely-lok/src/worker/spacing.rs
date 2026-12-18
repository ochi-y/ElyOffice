//! Word's document setting for punctuation and kana compression.

use std::{
    fs::File,
    io::{BufReader, Read},
};

use quick_xml::{
    events::Event,
    name::{Namespace, ResolveResult},
    reader::NsReader,
};

const WORD: &[u8] = b"http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const STRICT: &[u8] = b"http://purl.oclc.org/ooxml/wordprocessingml/main";
const MAX_SETTINGS: u64 = 2 * 1024 * 1024;

/// Ignore absent, encrypted or malformed settings.
pub(super) fn compression(url: &str) -> Option<i16> {
    let path = crate::file_path(url).ok()?;
    let ext = path.extension()?.to_str()?;
    if !["docx", "docm", "dotx", "dotm"]
        .iter()
        .any(|name| ext.eq_ignore_ascii_case(name))
    {
        return None;
    }
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path).ok()?)).ok()?;
    let part = archive.by_name("word/settings.xml").ok()?;
    if part.size() > MAX_SETTINGS {
        return None;
    }
    let mut data = Vec::new();
    part.take(MAX_SETTINGS + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > MAX_SETTINGS {
        return None;
    }
    let mut reader = NsReader::from_reader(data.as_slice());
    let mut depth = 0;
    loop {
        let (ns, event) = reader.read_resolved_event().ok()?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                if depth == 0
                    && (tag.local_name().as_ref() != b"settings"
                        || !matches!(ns, ResolveResult::Bound(Namespace(WORD | STRICT))))
                {
                    return None;
                }
                if depth == 1
                    && tag.local_name().as_ref() == b"characterSpacingControl"
                    && matches!(ns, ResolveResult::Bound(Namespace(WORD | STRICT)))
                {
                    for attr in tag.attributes() {
                        let attr = attr.ok()?;
                        let (bound, name) = reader.resolver().resolve_attribute(attr.key);
                        if name.as_ref() == b"val"
                            && matches!(bound, ResolveResult::Bound(Namespace(WORD | STRICT)))
                        {
                            return match attr.value.as_ref() {
                                b"doNotCompress" => Some(0),
                                b"compressPunctuation" => Some(1),
                                b"compressPunctuationAndJapaneseKana" => Some(2),
                                _ => None,
                            };
                        }
                    }
                }
                depth += usize::from(matches!(event, Event::Start(_)));
            }
            Event::End(_) => depth = depth.checked_sub(1)?,
            Event::Eof => return None,
            _ => {}
        }
    }
}
