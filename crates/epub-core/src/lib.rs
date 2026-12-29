//! EPUB解析コア（EPUBビューアー Mac版）
//! Android版 MainActivity.java / Electron版 epub.js の解析・配信まわりをRustへ移植したもの。
//! Tauri本体から分離してあり、単体でテストできる。

use regex::Regex;
use serde::Serialize;
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

pub const MAX_EPUB_BYTES: u64 = 400 * 1024 * 1024;

pub type Result<T> = std::result::Result<T, String>;

fn err<T>(message: &str) -> Result<T> {
    Err(message.to_string())
}

// ---------- ZIP読み取り ----------
struct ZipEntry {
    method: u16,
    comp_size: usize,
    local_offset: usize,
    flags: u16,
}

pub struct ZipReader {
    buffer: Vec<u8>,
    entries: HashMap<String, ZipEntry>,
    lower_names: HashMap<String, String>,
}

fn u16le(buf: &[u8], pos: usize) -> u16 {
    u16::from_le_bytes([buf[pos], buf[pos + 1]])
}
fn u32le(buf: &[u8], pos: usize) -> u32 {
    u32::from_le_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]])
}
fn u64le(buf: &[u8], pos: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&buf[pos..pos + 8]);
    u64::from_le_bytes(bytes)
}

impl ZipReader {
    pub fn new(buffer: Vec<u8>) -> Result<Self> {
        let mut reader = ZipReader {
            buffer,
            entries: HashMap::new(),
            lower_names: HashMap::new(),
        };
        reader.parse_central_directory()?;
        Ok(reader)
    }

    fn parse_central_directory(&mut self) -> Result<()> {
        let buf = &self.buffer;
        if buf.len() < 22 {
            return err("EPUBの形式ではありません（ZIPとして読めません）");
        }
        // End Of Central Directory を末尾から探す（コメント最大64KB）
        let mut eocd: Option<usize> = None;
        let min_pos = buf.len().saturating_sub(22 + 65536);
        let mut i = buf.len() - 22;
        loop {
            if u32le(buf, i) == 0x0605_4b50 {
                eocd = Some(i);
                break;
            }
            if i == min_pos {
                break;
            }
            i -= 1;
        }
        let eocd = match eocd {
            Some(pos) => pos,
            None => return err("EPUBの形式ではありません（ZIPとして読めません）"),
        };
        let mut count = u16le(buf, eocd + 10) as usize;
        let mut cd_size = u32le(buf, eocd + 12) as usize;
        let mut cd_offset = u32le(buf, eocd + 16) as usize;
        // ZIP64 の場合
        if count == 0xffff || cd_offset == 0xffff_ffff || cd_size == 0xffff_ffff {
            if eocd >= 20 {
                let locator_pos = eocd - 20;
                if u32le(buf, locator_pos) == 0x0706_4b50 {
                    let zip64_pos = u64le(buf, locator_pos + 8) as usize;
                    if zip64_pos + 56 <= buf.len() && u32le(buf, zip64_pos) == 0x0606_4b50 {
                        count = u64le(buf, zip64_pos + 32) as usize;
                        cd_size = u64le(buf, zip64_pos + 40) as usize;
                        cd_offset = u64le(buf, zip64_pos + 48) as usize;
                    }
                }
            }
        }
        let cd_end = (cd_offset + cd_size).min(buf.len());
        let mut pos = cd_offset;
        let mut entries: HashMap<String, ZipEntry> = HashMap::new();
        let mut lower_names: HashMap<String, String> = HashMap::new();
        for _ in 0..count {
            if pos + 46 > cd_end || u32le(buf, pos) != 0x0201_4b50 {
                break;
            }
            let flags = u16le(buf, pos + 8);
            let method = u16le(buf, pos + 10);
            let mut comp_size = u32le(buf, pos + 20) as usize;
            let mut size = u32le(buf, pos + 24) as usize;
            let name_len = u16le(buf, pos + 28) as usize;
            let extra_len = u16le(buf, pos + 30) as usize;
            let comment_len = u16le(buf, pos + 32) as usize;
            let mut local_offset = u32le(buf, pos + 42) as usize;
            let name_start = pos + 46;
            let name =
                String::from_utf8_lossy(&buf[name_start..name_start + name_len]).into_owned();
            // ZIP64 extra field
            if size == 0xffff_ffff || comp_size == 0xffff_ffff || local_offset == 0xffff_ffff {
                let mut epos = name_start + name_len;
                let eend = epos + extra_len;
                while epos + 4 <= eend {
                    let tag = u16le(buf, epos);
                    let len = u16le(buf, epos + 2) as usize;
                    if tag == 0x0001 {
                        let mut p = epos + 4;
                        if size == 0xffff_ffff {
                            size = u64le(buf, p) as usize;
                            p += 8;
                        }
                        if comp_size == 0xffff_ffff {
                            comp_size = u64le(buf, p) as usize;
                            p += 8;
                        }
                        if local_offset == 0xffff_ffff {
                            local_offset = u64le(buf, p) as usize;
                        }
                    }
                    epos += 4 + len;
                }
            }
            let _ = size;
            if !name.ends_with('/') {
                lower_names.insert(name.to_lowercase(), name.clone());
                entries.insert(
                    name,
                    ZipEntry {
                        method,
                        comp_size,
                        local_offset,
                        flags,
                    },
                );
            }
            pos += 46 + name_len + extra_len + comment_len;
        }
        if entries.is_empty() {
            return err("EPUBの中身が空です");
        }
        self.entries = entries;
        self.lower_names = lower_names;
        Ok(())
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let entry = match self.entries.get(name) {
            Some(entry) => Some(entry),
            None => self
                .lower_names
                .get(&name.to_lowercase())
                .and_then(|actual| self.entries.get(actual)),
        };
        let entry = match entry {
            Some(entry) => entry,
            None => return Ok(None),
        };
        if entry.flags & 0x1 != 0 {
            return err("DRMで暗号化されたEPUBは開けません");
        }
        let buf = &self.buffer;
        let pos = entry.local_offset;
        if pos + 30 > buf.len() || u32le(buf, pos) != 0x0403_4b50 {
            return err("EPUBの中身が壊れています");
        }
        let name_len = u16le(buf, pos + 26) as usize;
        let extra_len = u16le(buf, pos + 28) as usize;
        let data_start = pos + 30 + name_len + extra_len;
        let data_end = (data_start + entry.comp_size).min(buf.len());
        let data = &buf[data_start..data_end];
        match entry.method {
            0 => Ok(Some(data.to_vec())),
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(data);
                let mut out = Vec::new();
                decoder
                    .read_to_end(&mut out)
                    .map_err(|_| "EPUBの中身が壊れています".to_string())?;
                Ok(Some(out))
            }
            _ => err("対応していない圧縮形式のEPUBです"),
        }
    }
}

// ---------- パス・文字列 ----------
pub fn normalize_path(p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for segment in p.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(segment),
        }
    }
    parts.join("/")
}

fn dir_of(p: &str) -> &str {
    match p.rfind('/') {
        Some(slash) => &p[..slash],
        None => "",
    }
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(value) = u8::from_str_radix(hex, 16) {
                out.push(value);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn resolve_path(base_dir: &str, href: &str) -> String {
    let decoded = percent_decode(href);
    let without_hash = match decoded.find('#') {
        Some(hash) => &decoded[..hash],
        None => &decoded,
    };
    if let Some(stripped) = without_hash.strip_prefix('/') {
        return normalize_path(stripped);
    }
    if base_dir.is_empty() {
        return normalize_path(without_hash);
    }
    normalize_path(&format!("{}/{}", base_dir, without_hash))
}

fn decode_entities(s: &str) -> String {
    static NUMERIC: OnceLock<Regex> = OnceLock::new();
    let numeric = NUMERIC.get_or_init(|| Regex::new(r"&#(x[0-9a-fA-F]+|\d+);").unwrap());
    let replaced = numeric.replace_all(s, |caps: &regex::Captures| {
        let body = &caps[1];
        let code = if let Some(hex) = body.strip_prefix('x') {
            u32::from_str_radix(hex, 16).ok()
        } else {
            body.parse::<u32>().ok()
        };
        match code.and_then(char::from_u32) {
            Some(c) => c.to_string(),
            None => caps[0].to_string(),
        }
    });
    replaced
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

fn parse_attrs(attr_text: &str) -> HashMap<String, String> {
    static ATTR_RE: OnceLock<Regex> = OnceLock::new();
    let re = ATTR_RE.get_or_init(|| {
        Regex::new(r#"([A-Za-z_][\w:.-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap()
    });
    let mut attrs = HashMap::new();
    for caps in re.captures_iter(attr_text) {
        let value = caps
            .get(2)
            .or_else(|| caps.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        attrs.insert(caps[1].to_string(), decode_entities(value));
    }
    attrs
}

fn strip_tags(s: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]+>").unwrap());
    re.replace_all(s, "").into_owned()
}

/// ファイル名の自然順比較（第2巻 < 第10巻）
pub fn natural_compare(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a_chars.len() && j < b_chars.len() {
        let (ca, cb) = (a_chars[i], b_chars[j]);
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let mut i2 = i;
            while i2 < a_chars.len() && a_chars[i2].is_ascii_digit() {
                i2 += 1;
            }
            let mut j2 = j;
            while j2 < b_chars.len() && b_chars[j2].is_ascii_digit() {
                j2 += 1;
            }
            let na: String = a_chars[i..i2]
                .iter()
                .collect::<String>()
                .trim_start_matches('0')
                .to_string();
            let nb: String = b_chars[j..j2]
                .iter()
                .collect::<String>()
                .trim_start_matches('0')
                .to_string();
            let na = if na.is_empty() { "0".to_string() } else { na };
            let nb = if nb.is_empty() { "0".to_string() } else { nb };
            if na.len() != nb.len() {
                return na.len().cmp(&nb.len());
            }
            match na.cmp(&nb) {
                Ordering::Equal => {}
                other => return other,
            }
            i = i2;
            j = j2;
        } else {
            let la: String = ca.to_lowercase().collect();
            let lb: String = cb.to_lowercase().collect();
            match la.cmp(&lb) {
                Ordering::Equal => {}
                other => return other,
            }
            i += 1;
            j += 1;
        }
    }
    (a_chars.len() - i).cmp(&(b_chars.len() - j))
}

// ---------- EPUB本体 ----------
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TocEntry {
    pub label: String,
    pub depth: usize,
    pub anchor: Option<String>,
    pub path: String,
    pub spine_idx: usize,
}

#[derive(Clone)]
struct ManifestItem {
    media_type: String,
    properties: String,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BookMeta {
    pub file_path: String,
    pub source_name: String,
    pub title: String,
    pub author: String,
    pub language: String,
    pub fixed_layout: bool,
    pub progression: String,
    pub spine_count: usize,
    pub spine_paths: Vec<String>,
    pub toc: Vec<TocEntry>,
}

pub struct EpubBook {
    pub file_path: String,
    pub source_name: String,
    pub title: String,
    pub author: String,
    pub language: String,
    pub fixed_layout: bool,
    pub progression: String,
    pub spine_paths: Vec<String>,
    pub toc: Vec<TocEntry>,
    manifest_by_path: HashMap<String, ManifestItem>,
    zip: ZipReader,
}

impl EpubBook {
    pub fn open(file_path: &str) -> Result<Self> {
        let path = Path::new(file_path);
        let source_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let metadata =
            std::fs::metadata(path).map_err(|_| "ファイルが見つかりません".to_string())?;
        if metadata.len() > MAX_EPUB_BYTES {
            return err("ファイルが大きすぎます（400MBまで）");
        }
        let buffer = std::fs::read(path).map_err(|_| "ファイルが読めません".to_string())?;
        let zip = ZipReader::new(buffer)?;
        let mut book = EpubBook {
            file_path: file_path.to_string(),
            source_name,
            title: String::new(),
            author: String::new(),
            language: String::new(),
            fixed_layout: false,
            progression: "ltr".to_string(),
            spine_paths: Vec::new(),
            toc: Vec::new(),
            manifest_by_path: HashMap::new(),
            zip,
        };
        book.check_encryption()?;
        let opf_path = book.find_opf_path()?;
        book.parse_opf(&opf_path)?;
        if book.spine_paths.is_empty() {
            return err("本文（spine）が見つかりません");
        }
        if book.title.is_empty() {
            let base = book
                .source_name
                .strip_suffix(".epub")
                .or_else(|| book.source_name.strip_suffix(".EPUB"))
                .unwrap_or(&book.source_name);
            book.title = if base.is_empty() {
                "無題".to_string()
            } else {
                base.to_string()
            };
        }
        let _ = book.parse_toc();
        Ok(book)
    }

    fn read_text(&self, entry_path: &str) -> Option<String> {
        match self.zip.read(entry_path) {
            Ok(Some(bytes)) => Some(String::from_utf8_lossy(&bytes).into_owned()),
            _ => None,
        }
    }

    pub fn read_entry(&self, entry_path: &str) -> Result<Option<Vec<u8>>> {
        self.zip.read(entry_path)
    }

    fn check_encryption(&self) -> Result<()> {
        let xml = match self.read_text("META-INF/encryption.xml") {
            Some(xml) if xml.contains("CipherReference") => xml,
            _ => return Ok(()),
        };
        let re = Regex::new(r#"Algorithm\s*=\s*"([^"]+)""#).unwrap();
        let mut has_non_font = false;
        for caps in re.captures_iter(&xml) {
            let alg = &caps[1];
            if !alg.contains("idpf.org/2008/embedding") && !alg.contains("ns.adobe.com/pdf/enc#RC")
            {
                has_non_font = true;
            }
        }
        if has_non_font {
            return err("DRMで暗号化されたEPUBは開けません");
        }
        Ok(())
    }

    fn find_opf_path(&self) -> Result<String> {
        let xml = match self.read_text("META-INF/container.xml") {
            Some(xml) => xml,
            None => return err("EPUBの形式ではありません（container.xmlがありません）"),
        };
        let re = Regex::new(r"<rootfile\b([^>]*?)/?>").unwrap();
        for caps in re.captures_iter(&xml) {
            let attrs = parse_attrs(&caps[1]);
            if let Some(full_path) = attrs.get("full-path") {
                return Ok(normalize_path(&percent_decode(full_path)));
            }
        }
        err("EPUBの目録（OPF）が見つかりません")
    }

    fn parse_opf(&mut self, opf_path: &str) -> Result<()> {
        let xml = match self.read_text(opf_path) {
            Some(xml) => xml,
            None => return err("EPUBの目録（OPF）が読めません"),
        };
        let opf_dir = dir_of(opf_path).to_string();
        let mut by_id: HashMap<String, ManifestItem> = HashMap::new();

        if let Some(caps) = Regex::new(r"<package\b([^>]*)>").unwrap().captures(&xml) {
            let attrs = parse_attrs(&caps[1]);
            if let Some(lang) = attrs.get("language") {
                self.language = lang.clone();
            }
            if let Some(lang) = attrs.get("xml:lang") {
                self.language = lang.clone();
            }
        }
        // dc:title / dc:creator / dc:language
        for tag in ["title", "creator", "language"] {
            let pattern = format!(r"(?s)<(?:dc:)?{tag}\b[^>]*>(.*?)</(?:dc:)?{tag}\s*>");
            let re = Regex::new(&pattern).unwrap();
            if let Some(caps) = re.captures(&xml) {
                let text = decode_entities(&strip_tags(&caps[1])).trim().to_string();
                if text.is_empty() {
                    continue;
                }
                match tag {
                    "title" if self.title.is_empty() => self.title = text,
                    "creator" if self.author.is_empty() => self.author = text,
                    "language" if self.language.is_empty() => self.language = text,
                    _ => {}
                }
            }
        }
        // meta（rendition:layout など）
        let meta_re = Regex::new(r"(?s)<meta\b([^>]*?)(?:/>|>(.*?)</meta\s*>)").unwrap();
        for caps in meta_re.captures_iter(&xml) {
            let attrs = parse_attrs(&caps[1]);
            if attrs.get("property").map(|s| s.as_str()) == Some("rendition:layout") {
                let value = attrs.get("content").cloned().unwrap_or_else(|| {
                    caps.get(2)
                        .map(|m| m.as_str().to_string())
                        .unwrap_or_default()
                });
                if value.trim() == "pre-paginated" {
                    self.fixed_layout = true;
                }
            }
        }
        // manifest item
        let item_re = Regex::new(r"<item\b([^>]*?)/?>").unwrap();
        for caps in item_re.captures_iter(&xml) {
            let attrs = parse_attrs(&caps[1]);
            let (id, href) = match (attrs.get("id"), attrs.get("href")) {
                (Some(id), Some(href)) => (id.clone(), href.clone()),
                _ => continue,
            };
            let item = ManifestItem {
                media_type: attrs.get("media-type").cloned().unwrap_or_default(),
                properties: attrs.get("properties").cloned().unwrap_or_default(),
                path: resolve_path(&opf_dir, &href),
            };
            self.manifest_by_path
                .insert(item.path.clone(), item.clone());
            by_id.insert(id, item);
        }
        // spine
        if let Some(caps) = Regex::new(r"<spine\b([^>]*)>").unwrap().captures(&xml) {
            let attrs = parse_attrs(&caps[1]);
            if let Some(dir) = attrs.get("page-progression-direction") {
                self.progression = dir.clone();
            }
        }
        let ref_re = Regex::new(r"<itemref\b([^>]*?)/?>").unwrap();
        for caps in ref_re.captures_iter(&xml) {
            let attrs = parse_attrs(&caps[1]);
            if attrs.get("linear").map(|s| s.as_str()) == Some("no") {
                continue;
            }
            let item = match attrs.get("idref").and_then(|idref| by_id.get(idref)) {
                Some(item) => item,
                None => continue,
            };
            if let Some(properties) = attrs.get("properties") {
                if properties.contains("rendition:layout-pre-paginated") {
                    self.fixed_layout = true;
                }
            }
            self.spine_paths.push(item.path.clone());
        }
        Ok(())
    }

    fn parse_toc(&mut self) -> Result<()> {
        let mut nav: Option<ManifestItem> = None;
        let mut ncx: Option<ManifestItem> = None;
        for item in self.manifest_by_path.values() {
            if item.properties.split_whitespace().any(|p| p == "nav") {
                nav = Some(item.clone());
            }
            if item.media_type == "application/x-dtbncx+xml" {
                ncx = Some(item.clone());
            }
        }
        if let Some(nav) = nav {
            self.parse_nav(&nav.path.clone());
        }
        if self.toc.is_empty() {
            if let Some(ncx) = ncx {
                self.parse_ncx(&ncx.path.clone());
            }
        }
        Ok(())
    }

    fn add_toc(&mut self, label: &str, base_dir: &str, href: &str, depth: usize) {
        let label = decode_entities(&strip_tags(label));
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() || href.is_empty() {
            return;
        }
        let (path_part, anchor) = match href.find('#') {
            Some(hash) => (&href[..hash], Some(percent_decode(&href[hash + 1..]))),
            None => (href, None),
        };
        let entry_path = if path_part.is_empty() {
            String::new()
        } else {
            resolve_path(base_dir, path_part)
        };
        if let Some(spine_idx) = self.spine_paths.iter().position(|p| p == &entry_path) {
            self.toc.push(TocEntry {
                label,
                depth,
                anchor,
                path: entry_path,
                spine_idx,
            });
        }
    }

    fn parse_nav(&mut self, nav_path: &str) {
        let html = match self.read_text(nav_path) {
            Some(html) => html,
            None => return,
        };
        let base_dir = dir_of(nav_path).to_string();
        let nav_re = Regex::new(
            r#"(?is)<nav\b[^>]*epub:type\s*=\s*["'][^"']*toc[^"']*["'][^>]*>(.*?)</nav\s*>"#,
        )
        .unwrap();
        let scope = nav_re
            .captures(&html)
            .map(|caps| caps[1].to_string())
            .unwrap_or(html);
        let re = Regex::new(r"(?is)<(ol|/ol)\b[^>]*>|<a\b([^>]*)>(.*?)</a\s*>").unwrap();
        let mut depth: i64 = 0;
        // 借用の都合で先に集める
        let mut found: Vec<(String, String, usize)> = Vec::new();
        for caps in re.captures_iter(&scope) {
            if let Some(tag) = caps.get(1) {
                if tag.as_str().eq_ignore_ascii_case("ol") {
                    depth += 1;
                } else {
                    depth = (depth - 1).max(0);
                }
            } else if let (Some(attr_text), Some(label)) = (caps.get(2), caps.get(3)) {
                let attrs = parse_attrs(attr_text.as_str());
                if let Some(href) = attrs.get("href") {
                    found.push((
                        label.as_str().to_string(),
                        href.clone(),
                        (depth - 1).max(0) as usize,
                    ));
                }
            }
        }
        for (label, href, depth) in found {
            self.add_toc(&label, &base_dir, &href, depth);
        }
    }

    fn parse_ncx(&mut self, ncx_path: &str) {
        let xml = match self.read_text(ncx_path) {
            Some(xml) => xml,
            None => return,
        };
        let base_dir = dir_of(ncx_path).to_string();
        let re = Regex::new(
            r"(?s)<navPoint\b[^>]*>|</navPoint\s*>|<navLabel\b[^>]*>.*?<text\b[^>]*>(.*?)</text\s*>.*?</navLabel\s*>|<content\b([^>]*?)/?>",
        )
        .unwrap();
        let mut depth: i64 = 0;
        let mut label: Option<String> = None;
        let mut found: Vec<(String, String, usize)> = Vec::new();
        for caps in re.captures_iter(&xml) {
            let whole = caps[0].to_string();
            if whole.starts_with("<navPoint") {
                depth += 1;
                label = None;
            } else if whole.starts_with("</navPoint") {
                depth = (depth - 1).max(0);
            } else if let Some(text) = caps.get(1) {
                label = Some(text.as_str().to_string());
            } else if let Some(attr_text) = caps.get(2) {
                let attrs = parse_attrs(attr_text.as_str());
                if let (Some(label_text), Some(src)) = (label.take(), attrs.get("src")) {
                    found.push((label_text, src.clone(), (depth - 1).max(0) as usize));
                }
            }
        }
        for (label, href, depth) in found {
            self.add_toc(&label, &base_dir, &href, depth);
        }
    }

    pub fn viewport_of(&self, html: &str) -> (u32, u32) {
        let (mut w, mut h) = (800u32, 1200u32);
        let meta_re = Regex::new(
            r#"(?i)<meta[^>]+name\s*=\s*["']viewport["'][^>]+content\s*=\s*["']([^"']+)["']|<meta[^>]+content\s*=\s*["']([^"']+)["'][^>]+name\s*=\s*["']viewport["']"#,
        )
        .unwrap();
        let content = meta_re.captures(html).and_then(|caps| {
            caps.get(1)
                .or_else(|| caps.get(2))
                .map(|m| m.as_str().to_string())
        });
        if let Some(content) = content {
            if let Some(caps) = Regex::new(r"width\s*=\s*([0-9]+)")
                .unwrap()
                .captures(&content)
            {
                w = caps[1].parse().unwrap_or(w);
            }
            if let Some(caps) = Regex::new(r"height\s*=\s*([0-9]+)")
                .unwrap()
                .captures(&content)
            {
                h = caps[1].parse().unwrap_or(h);
            }
        } else if let Some(caps) =
            Regex::new(r#"(?i)viewBox\s*=\s*["'][0-9.]+\s+[0-9.]+\s+([0-9.]+)\s+([0-9.]+)["']"#)
                .unwrap()
                .captures(html)
        {
            w = caps[1]
                .parse::<f64>()
                .map(|v| v.round() as u32)
                .unwrap_or(w);
            h = caps[2]
                .parse::<f64>()
                .map(|v| v.round() as u32)
                .unwrap_or(h);
        }
        (w.max(1), h.max(1))
    }

    pub fn meta(&self) -> BookMeta {
        BookMeta {
            file_path: self.file_path.clone(),
            source_name: self.source_name.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            language: self.language.clone(),
            fixed_layout: self.fixed_layout,
            progression: self.progression.clone(),
            spine_count: self.spine_paths.len(),
            spine_paths: self.spine_paths.clone(),
            toc: self.toc.clone(),
        }
    }

    pub fn media_type_of(&self, entry_path: &str) -> Option<String> {
        self.manifest_by_path
            .get(entry_path)
            .map(|item| item.media_type.clone())
            .filter(|media_type| !media_type.is_empty())
    }
}

// ---------- 配信（本文HTMLへの注入） ----------
pub fn is_html_path(p: &str) -> bool {
    let lower = p.to_lowercase();
    lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm")
}

pub fn mime_type(book: Option<&EpubBook>, entry_path: &str) -> String {
    let p = entry_path.to_lowercase();
    // XHTMLをXMLとして渡すと注入スクリプトが実行されないため、HTMLとして渡す
    if is_html_path(&p) {
        return "text/html; charset=utf-8".to_string();
    }
    if let Some(media_type) = book.and_then(|b| b.media_type_of(entry_path)) {
        return media_type;
    }
    let mime = if p.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if p.ends_with(".jpg") || p.ends_with(".jpeg") {
        "image/jpeg"
    } else if p.ends_with(".png") {
        "image/png"
    } else if p.ends_with(".gif") {
        "image/gif"
    } else if p.ends_with(".svg") {
        "image/svg+xml"
    } else if p.ends_with(".webp") {
        "image/webp"
    } else if p.ends_with(".avif") {
        "image/avif"
    } else if p.ends_with(".ttf") {
        "font/ttf"
    } else if p.ends_with(".otf") {
        "font/otf"
    } else if p.ends_with(".woff") {
        "font/woff"
    } else if p.ends_with(".woff2") {
        "font/woff2"
    } else if p.ends_with(".mp3") {
        "audio/mpeg"
    } else if p.ends_with(".mp4") {
        "video/mp4"
    } else if p.ends_with(".js") {
        "text/javascript; charset=utf-8"
    } else {
        "application/octet-stream"
    };
    mime.to_string()
}

pub fn strip_scripts(html: &str) -> String {
    let script_re = Regex::new(r"(?is)<script\b[^>]*>.*?</script\s*>|<script\b[^>]*/>").unwrap();
    let embed_re =
        Regex::new(r"(?is)<(iframe|object|embed)\b[^>]*>.*?</(iframe|object|embed)\s*>").unwrap();
    let handler_re = Regex::new(r#"(?i)\son\w+\s*=\s*(?:"[^"]*"|'[^']*')"#).unwrap();
    let without_scripts = script_re.replace_all(html, "");
    let without_embeds = embed_re.replace_all(&without_scripts, "");
    handler_re.replace_all(&without_embeds, "").into_owned()
}

/// 本文iframeから親画面へ橋渡しする小さなスクリプト。
/// Android版の EpubBridge（Java）と同じ役目を postMessage で行う。
const BRIDGE_SHIM: &str = r#"
(function () {
  function send(type, args) {
    try { window.parent.postMessage({ __epubBridge: true, type: type, args: args }, '*'); } catch (e) {}
  }
  window.EpubBridge = {
    pageInfo: function (gen, idx, page, pages, frac, progress) { send('pageInfo', [gen, idx, page, pages, frac, progress]); },
    tap: function (zone) { send('tap', [zone]); },
    zoom: function (scale, panX, panY, cx, cy) { send('zoom', [scale, panX, panY, cx, cy]); },
    edge: function (dir, idx) { send('edge', [dir, idx]); },
    log: function (message) { send('log', [String(message)]); }
  };
  window.addEventListener('message', function (e) {
    var d = e.data;
    if (!d || !d.__epubCommand) return;
    if (d.command === 'step' && window.__epubStep) window.__epubStep(d.delta);
    if (d.command === 'goToFraction' && window.__epubGoToFraction) window.__epubGoToFraction(d.frac);
  });
  document.addEventListener('click', function (e) {
    var t = e.target;
    while (t && t !== document.body) {
      if (t.tagName && t.tagName.toLowerCase() === 'a' && t.getAttribute('href')) {
        var href = t.getAttribute('href');
        e.preventDefault();
        e.stopPropagation();
        send('link', [href, window.location.pathname]);
        return;
      }
      t = t.parentNode;
    }
  }, true);
})();
"#;

pub struct InjectParams {
    pub idx: usize,
    pub gen: u64,
    pub frac: f64,
    pub anchor: String,
    pub align: String,
    pub font_scale: u32,
}

pub fn inject_reader(
    book: &EpubBook,
    html: &str,
    params: &InjectParams,
    inject_css: &str,
    inject_js: &str,
) -> String {
    let mut cfg = serde_json::json!({
        "mode": if book.fixed_layout { "fixed" } else { "reflow" },
        "idx": params.idx,
        "gen": params.gen,
        "frac": params.frac,
        "anchor": params.anchor,
        "fontScale": params.font_scale,
        "progression": book.progression,
        "align": params.align,
    });
    if book.fixed_layout {
        let (w, h) = book.viewport_of(html);
        cfg["viewportW"] = serde_json::json!(w);
        cfg["viewportH"] = serde_json::json!(h);
    }
    let viewport_re = Regex::new(r#"(?i)<meta[^>]+name\s*=\s*["']viewport["'][^>]*>"#).unwrap();
    let mut html = viewport_re.replace_all(html, "").into_owned();
    let viewport = "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, maximum-scale=4, user-scalable=yes\"/>";
    let head_re = Regex::new(r"(?i)<head\b[^>]*>").unwrap();
    if let Some(m) = head_re.find(&html) {
        html.insert_str(m.end(), viewport);
    } else {
        html = format!("{}{}", viewport, html);
    }
    let injection = format!(
        "<style>{}</style><script>{}</script><script>window.__EPUB_CONFIG__={};</script><script>{}</script>",
        inject_css,
        BRIDGE_SHIM,
        cfg.to_string(),
        inject_js
    );
    let lower = html.to_lowercase();
    if let Some(pos) = lower.rfind("</body>") {
        html.insert_str(pos, &injection);
        html
    } else {
        format!("{}{}", html, injection)
    }
}
