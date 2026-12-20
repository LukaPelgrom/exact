//! Parity and edge-case tests for Markdown embed, video, widget fence,
//! table rule, figure, and plain-text fast paths.

#[path = "../../layout/api/tests/support/allocations.rs"]
mod allocations;

use exact_markdown::{embed, plain, segments_with_fences, video, Provider, Segment};

#[test]
fn embed_hosts_and_start_times() {
    let (other, misses, _, _) =
        allocations::measure(|| embed("https://example.com/watch?v=dQw4w9WgXcQ"));
    assert!(other.is_none());
    assert!(embed("ftp://youtube.com/watch?v=dQw4w9WgXcQ").is_none());
    let (yt, hits, _, _) = allocations::measure(|| {
        embed("https://WWW.YouTube.COM/watch?v=dQw4w9WgXcQ&t=90").expect("youtube")
    });
    // The result owns its id, URL, frame and poster.
    assert_eq!((misses, hits), (0, 4));
    assert_eq!(yt.provider, Provider::YouTube);
    assert_eq!(
        yt.frame,
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=90"
    );
    assert_eq!(
        yt.poster,
        "https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg"
    );
    let yt_nondigit =
        embed("https://WWW.YouTube.COM/watch?v=dQw4w9WgXcQ&t=1m30s").expect("youtube");
    assert_eq!(
        yt_nondigit.frame,
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ"
    );
    let yt_short = embed("https://M.YOUTU.BE/dQw4w9WgXcQ?start=42").expect("youtu.be");
    assert_eq!(
        yt_short.frame,
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=42"
    );
    assert_eq!(
        embed("https://MOBILE.X.COM/channel/status/1234567890")
            .unwrap()
            .provider,
        Provider::X
    );
    assert_eq!(
        embed("https://WWW.INSTAGRAM.COM/p/Cx12345678/")
            .unwrap()
            .provider,
        Provider::Instagram
    );
    assert_eq!(
        embed("https://WWW.TIKTOK.COM/@channel/video/7123456789012345678")
            .unwrap()
            .provider,
        Provider::TikTok
    );
}

#[test]
fn video_figures_fences_tables_and_plain_text() {
    assert!(video("https://cdn.example/demo.MP4?token=1#t=2"));
    assert!(video("clip.WebM"));
    assert!(!video("https://cdn.example/demo.png?ext=.mp4"));

    let doc = concat!(
        "Plain opening paragraph.\n\n",
        "![clip](https://cdn.example/demo.MP4?token=1)\n\n",
        "![photo](https://cdn.example/pic.png \"Nice title\")\n\n",
        "![plain](https://cdn.example/plain.png)\n\n",
        "```EXACT-CHART\n{\"v\":1}\n```\n\n",
        "```rust\nlet x = 1;\n```\n\n",
        "A | B\n:-- | --:\n1 | 2\n"
    );
    let segs = segments_with_fences(doc, 0);
    assert!(segs.iter().any(
        |s| matches!(s, Segment::Video { src, .. } if src == "https://cdn.example/demo.MP4?token=1")
    ));
    assert!(segs.iter().any(|s| matches!(
        s,
        Segment::Image { caption, src } if *caption == "photo" && src == "https://cdn.example/pic.png"
    )));
    assert!(segs.iter().any(|s| matches!(
        s,
        Segment::Image { caption, src } if *caption == "plain" && src == "https://cdn.example/plain.png"
    )));
    assert!(segs.iter().any(
        |s| matches!(s, Segment::Widget { kind, closed: true, .. } if *kind == "EXACT-CHART")
    ));
    assert!(segs
        .iter()
        .any(|s| matches!(s, Segment::Fence { lang, .. } if *lang == "rust")));
    assert!(segs.iter().any(|s| matches!(s, Segment::Table { .. })));

    let rich = concat!(
        "# Title\n\n",
        "Mix **bold** with [a](https://ex.org) and `code`.\n\n",
        "> Quoted *line*\n\n",
        "- [x] Done item\n"
    );
    let pl = plain(rich);
    assert!(pl.contains("Done item"));
    assert!(pl.contains("Quoted line"));
}

#[test]
fn figure_destinations_end_at_unicode_whitespace() {
    for separator in ['\u{a0}', '\u{2003}', '\u{b}'] {
        let doc = format!("![clip](movie.mp4{separator}extra)");
        let segments = segments_with_fences(&doc, 0);
        assert!(
            matches!(segments.as_slice(), [Segment::Video { src, .. }] if src == "movie.mp4"),
            "{segments:?}"
        );
    }
}
