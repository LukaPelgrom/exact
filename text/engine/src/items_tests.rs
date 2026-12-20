use super::*;

#[test]
fn long_space_runs_yield_and_keep_the_full_source_range() {
    use core::future::Future;
    use core::task::{Context, Poll, Waker};
    for n in [512, 4096] {
        let text = format!("é{}語", " ".repeat(n));
        let mut work = crate::work::Work::scheduled(Default::default());
        let mut job = core::pin::pin!(Flow::from_collapsed_spaces_steps(&text, 6, &mut work));
        let mut yields = 0;
        let flow = loop {
            match job.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
                Poll::Pending => yields += 1,
                Poll::Ready(flow) => break flow,
            }
        };
        assert!(yields >= n / 256, "{yields} yields for {n} spaces");
        assert_eq!(&*flow.text, "é 語");
        assert_eq!(flow.source(1), 2..2 + n);
        assert_eq!(flow.source(2), 2 + n..text.len());
    }
}

#[test]
fn reading_items_between_appends_keeps_the_contiguous_view() {
    for count in [8192, 65_536] {
        let start = std::time::Instant::now();
        let mut items = Items::default();
        assert!(items.items().is_empty());
        let mut copies = 0;
        for i in 0..count {
            let view = items.contiguous.get().unwrap();
            copies += 1 + if view.len() == view.capacity() {
                view.len()
            } else {
                0
            };
            items.push(ItemKind::Tab, i..i + 1, 0);
            assert!(
                items.contiguous.get().is_some(),
                "append discarded the view"
            );
            assert_eq!(items.items().len(), i + 1);
        }
        assert!(copies <= 3 * count);
        assert!(items.items().iter().eq(items.iter()));
        assert_eq!(items.text(), "\t".repeat(count));
        println!(
            "{count} appends, at most {copies} item copies, {} ns",
            start.elapsed().as_nanos()
        );
    }
}

#[test]
fn plain_text_chunks_preserve_scalar_offsets_and_the_paragraph_hash() {
    for text in ["a".repeat(1024), "a".repeat(255) + "🚀é" + &"b".repeat(600)] {
        let mut work = crate::work::Work::scheduled(Default::default());
        let flow = crate::work::finish(Flow::from_plain_text_steps(&text, &mut work));
        assert_eq!(flow.text, exact_layout::ShapeParagraph::from(text.as_str()));
        assert!(flow
            .cells
            .iter()
            .map(|cell| (cell.byte(), cell.ch()))
            .eq(text.char_indices()));
    }
}
