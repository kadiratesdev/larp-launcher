use std::ops::Range;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::slot_codec::{invalid, put_word, word};
use super::{BlockInfo, tr};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const TABLE_HEADER: usize = 16;
const TABLE_ENTRY: usize = 20;
const CODE: &str = "$0x7a47cb05";
const SCRIPT: &str = "$0x24d043f2";

struct Entry {
    hash: u32,
    range: Range<usize>,
}

pub(super) struct Document {
    bytes: Vec<u8>,
    entries: Vec<Entry>,
    code_count: usize,
    end: usize,
    extra_padding: usize,
}

pub(super) struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

#[derive(Clone, Copy)]
pub(super) struct Token<'a> {
    pub text: &'a str,
    pub offset: usize,
}

impl<'a> Token<'a> {
    pub fn range(self) -> Range<usize> {
        self.offset..self.offset + self.text.len()
    }

    pub fn child(self, key: &str) -> Option<Self> {
        let mut matches = self.members()?.into_iter().filter(|(name, _)| name == key);
        let (_, first) = matches.next()?;
        matches.next().is_none().then_some(first)
    }

    pub fn array(self) -> Option<Vec<Self>> {
        if !self.text.trim_start().starts_with('[') {
            return None;
        }
        Some(
            self.members()?
                .into_iter()
                .map(|(_, token)| token)
                .collect(),
        )
    }

    pub fn column(self) -> Option<Vec<Self>> {
        if self.text.trim_start().starts_with('[') {
            return self.array();
        }
        if let Some(values) = self.child("$data") {
            return values.array();
        }
        matches!(
            self.child("$content")?.quoted()?,
            "int_array" | "int64_array" | "bool_array"
        )
        .then(Vec::new)
    }

    pub fn quoted(self) -> Option<&'a str> {
        serde_json::from_str::<&str>(self.text).ok()
    }

    pub fn integer(self) -> Option<i64> {
        self.text.parse().ok()
    }

    pub fn number(self) -> Option<f64> {
        self.text.parse::<f64>().ok().filter(|n| n.is_finite())
    }

    pub fn boolean(self) -> Option<bool> {
        self.text.parse().ok()
    }

    pub fn display(self) -> String {
        if self.text.len() > 32 * 1024 {
            return self.text.to_owned();
        }
        let mut output = String::with_capacity(self.text.len());
        let mut depth = 0usize;
        let mut quoted = false;
        let mut escaped = false;
        fn line(output: &mut String, depth: usize) {
            output.push('\n');
            output.extend(std::iter::repeat_n(' ', 2 * depth));
        }
        for c in self.text.chars() {
            if quoted {
                output.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    quoted = false;
                }
                continue;
            }
            match c {
                '"' => {
                    quoted = true;
                    output.push(c);
                }
                '{' | '[' => {
                    output.push(c);
                    depth += 1;
                    line(&mut output, depth);
                }
                '}' | ']' => {
                    depth = depth.saturating_sub(1);
                    line(&mut output, depth);
                    output.push(c);
                }
                ',' => {
                    output.push(c);
                    line(&mut output, depth);
                }
                ':' => output.push_str(": "),
                '\t' | '\r' | '\n' | ' ' => (),
                _ => output.push(c),
            }
        }
        output
    }

    pub fn members(self) -> Option<Vec<(String, Self)>> {
        let json = self.text;
        let first = json.trim_start();
        let object = match first.as_bytes().first()? {
            b'{' => true,
            b'[' => false,
            _ => return None,
        };
        let close = if object { b'}' } else { b']' };
        let skip = |offset| json.len() - json[offset..].trim_start().len();
        let mut cursor = json.len() - first.len() + 1;
        let mut members = Vec::new();
        loop {
            cursor = skip(cursor);
            if *json.as_bytes().get(cursor)? == close {
                return Some(members);
            }
            let label = if object {
                let mut key =
                    serde_json::Deserializer::from_str(&json[cursor..]).into_iter::<String>();
                let name = key.next()?.ok()?;
                cursor = skip(cursor + key.byte_offset());
                if json.as_bytes().get(cursor)? != &b':' {
                    return None;
                }
                cursor = skip(cursor + 1);
                name
            } else {
                format!("[{}]", members.len())
            };
            let mut value =
                serde_json::Deserializer::from_str(&json[cursor..]).into_iter::<&RawValue>();
            let stored = value.next()?.ok()?.get();
            members.push((
                label,
                Self {
                    text: stored,
                    offset: self.offset + cursor,
                },
            ));
            cursor = skip(cursor + value.byte_offset());
            match *json.as_bytes().get(cursor)? {
                b',' => cursor += 1,
                end if end == close => return Some(members),
                _ => return None,
            }
        }
    }
}

#[derive(Deserialize)]
struct Root<'a> {
    #[serde(borrow, rename = "CodeSaveBlocks")]
    code: Vec<&'a RawValue>,
    #[serde(borrow, rename = "ScriptSaveBlocks")]
    script: Vec<&'a RawValue>,
}

impl Document {
    pub(super) fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() < TABLE_HEADER
            || bytes.len() > MAX_BYTES
            || !bytes.len().is_multiple_of(16)
            || &bytes[..8] != b"JSAV\x03\0\0\0"
        {
            return Err(invalid());
        }
        let code_count = word(&bytes, 8);
        let script_count = word(&bytes, 12);
        let count = code_count
            .checked_add(script_count)
            .filter(|&n| n <= 10_000)
            .ok_or_else(invalid)?;
        let table_end = TABLE_HEADER + count * TABLE_ENTRY;
        let start = table_end.next_multiple_of(16);
        let end = bytes.iter().rposition(|&b| b != 0).ok_or_else(invalid)? + 1;
        if start >= end
            || bytes.len() - end >= 32
            || !bytes[table_end..start].iter().all(|&b| b == 0)
        {
            return Err(invalid());
        }
        let body = std::str::from_utf8(&bytes[start..end]).map_err(|_| invalid())?;
        let root: Root<'_> = serde_json::from_str(body).map_err(|_| invalid())?;
        if root.code.len() != code_count || root.script.len() != script_count {
            return Err(invalid());
        }
        let mut entries = Vec::with_capacity(count);
        let mut previous_end = start;
        for (index, raw) in root.code.into_iter().chain(root.script).enumerate() {
            let at = TABLE_HEADER + index * TABLE_ENTRY;
            let hash = word(&bytes, at) as u32;
            let offset = word(&bytes, at + 12);
            let length = word(&bytes, at + 16);
            let raw = raw.get();
            let expected = start + (raw.as_ptr() as usize - body.as_ptr() as usize);
            if offset != expected || length != raw.len() || offset < previous_end {
                return Err(invalid());
            }
            let wrapper = if index < code_count { CODE } else { SCRIPT };
            let only_value = Token { text: raw, offset }
                .child(wrapper)
                .and_then(Token::members)
                .ok_or_else(invalid)?;
            if only_value.len() != 1 || only_value[0].0 != format!("$0x{hash:08x}") {
                return Err(invalid());
            }
            previous_end = offset + length;
            entries.push(Entry {
                hash,
                range: offset..previous_end,
            });
        }
        let extra_padding = bytes.len() - end.next_multiple_of(16);
        Ok(Self {
            bytes,
            entries,
            code_count,
            end,
            extra_padding,
        })
    }

    pub(super) fn list(&self) -> Vec<BlockInfo> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, entry)| BlockInfo {
                index,
                hash: format!("{:08x}", entry.hash),
                script: index >= self.code_count,
                bytes: entry.range.len(),
            })
            .collect()
    }

    pub(super) fn raw(&self, index: usize) -> Option<Token<'_>> {
        let range = self.entries.get(index)?.range.clone();
        Some(Token {
            text: std::str::from_utf8(&self.bytes[range.clone()]).ok()?,
            offset: range.start,
        })
    }

    pub(super) fn block(&self, hash: u32) -> Option<Token<'_>> {
        let mut matches = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.hash == hash);
        let (index, _) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        self.raw(index)?
            .child(if index < self.code_count {
                CODE
            } else {
                SCRIPT
            })?
            .child(&format!("$0x{hash:08x}"))
    }

    pub(super) fn rewrite(&self, mut edits: Vec<Edit>) -> Result<Vec<u8>, String> {
        edits.sort_by_key(|edit| edit.range.start);
        let mut rewritten = Vec::new();
        let mut cursor = 0;
        for edit in &edits {
            if edit.range.start < cursor || edit.range.end > self.end {
                return Err(tr(
                    "Aynı kayıt bloğundaki form ve JSON düzenlemelerini ayrı uygulayın.",
                )
                .to_owned());
            }
            rewritten.extend_from_slice(&self.bytes[cursor..edit.range.start]);
            rewritten.extend_from_slice(edit.text.as_bytes());
            cursor = edit.range.end;
        }
        rewritten.extend_from_slice(&self.bytes[cursor..self.end]);
        let padded = rewritten.len().next_multiple_of(16) + self.extra_padding;
        if padded > MAX_BYTES {
            return Err(invalid());
        }
        rewritten.resize(padded, 0);
        for (index, entry) in self.entries.iter().enumerate() {
            let mut offset = entry.range.start as isize;
            let mut length = entry.range.len() as isize;
            for edit in &edits {
                let delta = edit.text.len() as isize - edit.range.len() as isize;
                if edit.range.end <= entry.range.start {
                    offset += delta;
                } else if edit.range.start >= entry.range.start && edit.range.end <= entry.range.end
                {
                    length += delta;
                } else if edit.range.start < entry.range.end {
                    return Err(invalid());
                }
            }
            let at = TABLE_HEADER + index * TABLE_ENTRY;
            put_word(&mut rewritten, at + 12, offset as usize);
            put_word(&mut rewritten, at + 16, length as usize);
        }
        Ok(rewritten)
    }
}
