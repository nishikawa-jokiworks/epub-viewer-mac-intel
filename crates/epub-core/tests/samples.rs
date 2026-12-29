//! サンプルEPUBの解析・注入テスト。
//! EPUBはテストの中で組み立てるので、外部ファイルなしでどこでも実行できる。

use epub_core::{inject_reader, natural_compare, strip_scripts, EpubBook, InjectParams};
use std::cmp::Ordering;
use std::path::PathBuf;

// ---------- 最小限のZIP書き出し（無圧縮） ----------
fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xffff_ffff;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn zip_store(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, content) in entries {
        let data = content.as_bytes();
        let crc = crc32(data);
        let local_offset = out.len() as u32;
        // ローカルヘッダ
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8フラグ
        out.extend_from_slice(&0u16.to_le_bytes()); // 無圧縮
        out.extend_from_slice(&0u16.to_le_bytes()); // 時刻
        out.extend_from_slice(&0u16.to_le_bytes()); // 日付
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // セントラルディレクトリ
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

const CONTAINER: &str = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

fn page(body: &str) -> String {
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>p</title></head><body>{}</body></html>",
        body
    )
}

fn write_sample(name: &str, entries: &[(&str, &str)]) -> String {
    let mut path = std::env::temp_dir();
    path.push(format!("epub-core-test-{}-{}.epub", std::process::id(), name));
    std::fs::write(&path, zip_store(entries)).unwrap();
    path.to_string_lossy().into_owned()
}

fn vertical_sample() -> EpubBook {
    let opf = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>サンプル小説（縦書き）</dc:title>
    <dc:creator>ヨキワークス</dc:creator>
    <dc:language>ja</dc:language>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="chapter1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="chapter2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine page-progression-direction="rtl">
    <itemref idref="c1"/>
    <itemref idref="c2"/>
  </spine>
</package>"#;
    let nav = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body><nav epub:type="toc"><ol>
<li><a href="chapter1.xhtml">第一章 はじまり</a></li>
<li><a href="chapter1.xhtml#note">注釈</a></li>
<li><a href="chapter2.xhtml">第二章 つづき</a></li>
</ol></nav></body></html>"#;
    let path = write_sample(
        "vertical",
        &[
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", opf),
            ("OEBPS/nav.xhtml", nav),
            ("OEBPS/chapter1.xhtml", &page("<p>第一章</p>")),
            ("OEBPS/chapter2.xhtml", &page("<p>第二章</p>")),
        ],
    );
    EpubBook::open(&path).expect("縦書きサンプルが開ける")
}

fn fixed_sample() -> EpubBook {
    let mut manifest = String::new();
    let mut spine = String::new();
    for i in 1..=6 {
        manifest.push_str(&format!(
            "<item id=\"p{i}\" href=\"page{i}.xhtml\" media-type=\"application/xhtml+xml\"/>"
        ));
        spine.push_str(&format!("<itemref idref=\"p{i}\"/>"));
    }
    let opf = format!(
        r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>サンプル漫画（固定レイアウト）</dc:title>
    <dc:creator>ヨキワークス</dc:creator>
    <meta property="rendition:layout">pre-paginated</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    {manifest}
  </manifest>
  <spine page-progression-direction="rtl">{spine}</spine>
</package>"#
    );
    let nav = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body><nav epub:type="toc"><ol>
<li><a href="page1.xhtml">表紙</a></li>
<li><a href="page2.xhtml">本編</a></li>
</ol></nav></body></html>"#;
    let fixed_page = |n: usize| {
        format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta name=\"viewport\" content=\"width=800, height=1200\"/></head><body><p>{n}ページ目</p></body></html>"
        )
    };
    let pages: Vec<String> = (1..=6).map(fixed_page).collect();
    let mut entries: Vec<(&str, &str)> = vec![
        ("mimetype", "application/epub+zip"),
        ("META-INF/container.xml", CONTAINER),
        ("OEBPS/content.opf", &opf),
        ("OEBPS/nav.xhtml", nav),
    ];
    let names: Vec<String> = (1..=6).map(|i| format!("OEBPS/page{}.xhtml", i)).collect();
    for (name, content) in names.iter().zip(pages.iter()) {
        entries.push((name, content));
    }
    let path = write_sample("fixed", &entries);
    EpubBook::open(&path).expect("固定レイアウトサンプルが開ける")
}

fn horizontal_sample() -> EpubBook {
    let opf = r#"<?xml version="1.0"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Sample Book (Horizontal)</dc:title>
    <dc:creator>joki-works</dc:creator>
    <dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="c1" href="chapter1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine page-progression-direction="ltr">
    <itemref idref="c1"/>
  </spine>
</package>"#;
    let nav = r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<body><nav epub:type="toc"><ol>
<li><a href="chapter1.xhtml">Chapter 1</a></li>
</ol></nav></body></html>"#;
    let path = write_sample(
        "horizontal",
        &[
            ("mimetype", "application/epub+zip"),
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", opf),
            ("OEBPS/nav.xhtml", nav),
            ("OEBPS/chapter1.xhtml", &page("<p>Hello</p>")),
        ],
    );
    EpubBook::open(&path).expect("横書きサンプルが開ける")
}

#[test]
fn vertical_reflow() {
    let book = vertical_sample();
    assert_eq!(book.title, "サンプル小説（縦書き）");
    assert_eq!(book.author, "ヨキワークス");
    assert!(!book.fixed_layout);
    assert_eq!(book.progression, "rtl");
    assert_eq!(book.spine_paths.len(), 2);
    assert_eq!(book.toc.len(), 3);
    assert_eq!(book.toc[0].label, "第一章 はじまり");
    assert_eq!(book.toc[0].spine_idx, 0);
    assert_eq!(book.toc[1].label, "注釈");
    assert_eq!(book.toc[2].label, "第二章 つづき");
    assert_eq!(book.toc[2].spine_idx, 1);
}

#[test]
fn fixed_layout_manga() {
    let book = fixed_sample();
    assert_eq!(book.title, "サンプル漫画（固定レイアウト）");
    assert!(book.fixed_layout);
    assert_eq!(book.progression, "rtl");
    assert_eq!(book.spine_paths.len(), 6);
    assert_eq!(book.toc.len(), 2);
    let first = book
        .read_entry(&book.spine_paths[0])
        .unwrap()
        .expect("表紙が読める");
    let html = String::from_utf8_lossy(&first);
    assert_eq!(book.viewport_of(&html), (800, 1200));
}

#[test]
fn horizontal_reflow() {
    let book = horizontal_sample();
    assert_eq!(book.title, "Sample Book (Horizontal)");
    assert!(!book.fixed_layout);
    assert_eq!(book.progression, "ltr");
    assert_eq!(book.spine_paths.len(), 1);
    assert_eq!(book.toc.len(), 1);
}

#[test]
fn every_spine_entry_readable_and_injectable() {
    for book in [vertical_sample(), fixed_sample(), horizontal_sample()] {
        for (idx, spine_path) in book.spine_paths.iter().enumerate() {
            let bytes = book
                .read_entry(spine_path)
                .unwrap()
                .unwrap_or_else(|| panic!("{} が読めません", spine_path));
            let html = strip_scripts(&String::from_utf8_lossy(&bytes));
            let injected = inject_reader(
                &book,
                &html,
                &InjectParams {
                    idx,
                    gen: 1,
                    frac: 0.0,
                    anchor: String::new(),
                    align: "center".to_string(),
                    font_scale: 100,
                },
                "/* css */",
                "/* js */",
            );
            assert!(injected.contains("__EPUB_CONFIG__"));
            assert!(injected.contains("EpubBridge"));
        }
    }
}

#[test]
fn natural_sort() {
    let mut names = vec!["第10巻", "第2巻", "第1巻"];
    names.sort_by(|a, b| natural_compare(a, b));
    assert_eq!(names, vec!["第1巻", "第2巻", "第10巻"]);
    assert_eq!(natural_compare("a2", "a10"), Ordering::Less);
}

#[test]
fn non_epub_rejected() {
    let mut path: PathBuf = std::env::temp_dir();
    path.push(format!("epub-core-test-{}-not-epub.epub", std::process::id()));
    std::fs::write(&path, b"this is not a zip file").unwrap();
    assert!(EpubBook::open(&path.to_string_lossy()).is_err());
}
