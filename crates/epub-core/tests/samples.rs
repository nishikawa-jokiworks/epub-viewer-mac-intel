//! サンプルEPUB3点（../../dist/）の解析・注入テスト。
//! Electron版 test/epub.test.js と同じ確認内容。

use epub_core::{inject_reader, natural_compare, strip_scripts, EpubBook, InjectParams};
use std::cmp::Ordering;
use std::path::PathBuf;

fn sample_path(name: &str) -> String {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("../../../dist");
    path.push(name);
    path.to_string_lossy().into_owned()
}

fn open_sample(name: &str) -> EpubBook {
    EpubBook::open(&sample_path(name)).unwrap_or_else(|e| panic!("{} が開けません: {}", name, e))
}

#[test]
fn vertical_reflow() {
    let book = open_sample("sample-reflow-vertical.epub");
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
    let book = open_sample("sample-fixed-manga.epub");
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
    let book = open_sample("sample-reflow-horizontal.epub");
    assert_eq!(book.title, "Sample Book (Horizontal)");
    assert!(!book.fixed_layout);
    assert_eq!(book.progression, "ltr");
    assert_eq!(book.spine_paths.len(), 1);
    assert_eq!(book.toc.len(), 1);
}

#[test]
fn every_spine_entry_readable_and_injectable() {
    for name in [
        "sample-reflow-vertical.epub",
        "sample-fixed-manga.epub",
        "sample-reflow-horizontal.epub",
    ] {
        let book = open_sample(name);
        for (idx, spine_path) in book.spine_paths.iter().enumerate() {
            let bytes = book
                .read_entry(spine_path)
                .unwrap()
                .unwrap_or_else(|| panic!("{} の {} が読めません", name, spine_path));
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
            assert!(injected.contains("__EPUB_CONFIG__"), "{}", name);
            assert!(injected.contains("EpubBridge"), "{}", name);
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
    let result = EpubBook::open(&sample_path("epub-viewer-v1.0.6.apk"));
    // APKはZIPだがcontainer.xmlが無いので開けない。ファイルが無ければそれもエラー。
    assert!(result.is_err());
}
