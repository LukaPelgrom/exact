use super::{SpanKeys, TicketEdits, Tickets};
use exact_collection_api::{Cut, Span, Ticket};

#[test]
fn removals_keep_the_maximum_until_the_oldest_capture_reaches_it() {
    let mut tickets = Tickets::default();
    let ticket = |head| Ticket {
        grant: 1,
        source: 1,
        collection: 1,
        span: Span {
            prefix: vec![],
            lo: Cut::Low,
            hi: Cut::High,
        },
        captured_seq: head,
        nonce: 0,
    };
    let span = SpanKeys {
        prefix: vec![],
        lo: vec![0],
        hi: vec![2],
    };
    let oldest = tickets.capture(ticket(1), span.clone()).unwrap();
    let next = tickets.capture(ticket(7), span).unwrap();
    let mut first = TicketEdits::default();
    first.record(&tickets, 1, &[1], 7);
    first.record(&tickets, 1, &[2], 5);
    first.publish(&mut tickets);
    let mut second = TicketEdits::default();
    second.record(&tickets, 1, &[1], 6);
    second.record(&tickets, 1, &[2], 9);
    second.record(&tickets, 1, &[2], 8);
    second.publish(&mut tickets);
    assert_eq!(
        tickets.books[&1].removed,
        [(vec![1], 7), (vec![2], 9)].into()
    );
    tickets.cancel(1, &oldest).unwrap();
    assert_eq!(tickets.books[&1].removed, [(vec![2], 9)].into());
    tickets.cancel(1, &next).unwrap();
    assert!(tickets.books[&1].removed.is_empty() && tickets.books[&1].stamps.is_empty());
}
