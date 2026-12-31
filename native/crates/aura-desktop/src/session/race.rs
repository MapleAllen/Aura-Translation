use super::*;
use crate::{mock, selection::Target, shared::Source};
use std::sync::mpsc;

fn target(x: f64) -> Target {
    Target {
        source: Source::fixture("fixture", 123, 456),
        point: CursorAnchor { x, y: 80. },
    }
}

fn offer(s: &mut Session, x: f64, source: &str) -> u64 {
    let id = s.begin(target(x));
    assert_eq!(s.offer(id, Some(source)).unwrap().x, x);
    id
}

fn start(s: &mut Session, x: f64, source: &str, now: Instant) -> u64 {
    let id = offer(s, x, source);
    assert!(s.accept(id).is_some());
    assert!(s.confirm(id, Some(source), now));
    id
}

fn part(token: u64, prefix: &'static str, done: bool) -> Chunk {
    Chunk {
        token,
        prefix,
        done,
    }
}

#[test]
fn close_during_confirmation_revokes_the_pinned_replacement() {
    let mut s = Session::default();
    let now = Instant::now();
    let a = start(&mut s, 1., "A", now);
    s.chunk(part(a, "A translated", true)).unwrap();
    s.pin(a).unwrap();
    let b = offer(&mut s, 2., "B");
    s.accept(b).unwrap();
    assert!(s.close(a));
    assert!(!s.confirm(b, Some("B"), now));
    assert!(s.panel().is_none());
}

#[test]
fn offers_are_consumed_once_and_old_clicks_cannot_take_the_new_offer() {
    let mut s = Session::default();
    let a = offer(&mut s, 0., "A");
    let b = offer(&mut s, 1., "B");
    assert!(s.accept(a).is_none());
    assert!(s.accept(b).is_some());
    assert!(s.accept(b).is_none());
    assert!(s.confirm(b, Some("B"), Instant::now()));
    assert!(!s.confirm(b, Some("B"), Instant::now()));
}

#[test]
fn stale_native_read_or_changed_selection_never_starts_a_stream() {
    let mut s = Session::default();
    let a = s.begin(target(0.));
    let b = offer(&mut s, 1., "B");
    assert!(s.offer(a, Some("A")).is_none());
    s.accept(b).unwrap();
    assert!(!s.confirm(b, Some("Changed"), Instant::now()));
    assert!(s.panel().is_none());
    assert!(s.accept(b).is_none());
}

#[test]
fn delayed_a_cannot_append_finish_expire_or_close_b() {
    let mut s = Session::default();
    let now = Instant::now();
    let a = start(&mut s, 0., "A", now);
    s.chunk(part(a, "earlier", false)).unwrap();
    let b = start(&mut s, 10., "B", now);
    s.chunk(part(b, "新的", false)).unwrap();
    assert!(s.chunk(part(a, "earlier A", false)).is_none());
    assert!(s.chunk(part(a, "earlier A", true)).is_none());
    assert!(s.still_valid(a, None));
    assert!(!s.close(a));
    assert!(s.pin(a).is_none());
    assert_eq!(s.monitored().unwrap().fingerprint, fingerprint("B"));
    assert_eq!(s.panel().unwrap().output, "新的");
    assert_eq!(
        s.chunk(part(b, "新的结果", true)).unwrap().output,
        "新的结果"
    );
}

#[test]
fn close_cancels_and_reopening_the_same_text_uses_a_new_generation() {
    let mut s = Session::default();
    let now = Instant::now();
    let a = start(&mut s, 1., "same", now);
    assert!(s.close(a));
    assert!(s.loading(now + Duration::from_secs(2)).is_none());
    assert!(s.chunk(part(a, "late", true)).is_none());
    let b = start(&mut s, 1., "same", now);
    assert_ne!(a, b);
    s.chunk(part(b, "fresh", true)).unwrap();
    assert!(s.chunk(part(a, "late", true)).is_none());
    assert_eq!(s.copy(b), Some("fresh"));
}

#[test]
fn first_chunk_suppresses_loading_and_slow_requests_wait_160ms() {
    let mut s = Session::default();
    let now = Instant::now();
    let a = start(&mut s, 0., "A", now);
    assert!(s.loading(now + Duration::from_millis(159)).is_none());
    assert_eq!(
        s.loading(now + Duration::from_millis(160)).unwrap().token,
        a
    );
    assert!(s.loading(now + Duration::from_millis(170)).is_none());
    let b = start(&mut s, 2., "B", now);
    s.chunk(part(b, "early", false)).unwrap();
    assert!(s.loading(now + Duration::from_millis(161)).is_none());
}

#[test]
fn pin_survives_outside_and_only_an_accepted_offer_replaces_it() {
    let mut s = Session::default();
    let now = Instant::now();
    let a = start(&mut s, 3., "A", now);
    s.chunk(part(a, "first", true)).unwrap();
    assert!(s.pin(a).unwrap().pinned);
    s.dismiss(false);
    assert_eq!(s.copy(a), Some("first"));
    let b = offer(&mut s, 200., "B");
    assert_eq!(s.copy(a), Some("first"));
    s.accept(b).unwrap();
    assert!(s.confirm(b, Some("B"), now));
    assert!(s.panel().unwrap().pinned);
    assert_eq!(s.panel().unwrap().anchor.x, 3.);
    assert!(s.copy(a).is_none());
    assert!(!s.pin(b).unwrap().pinned);
    s.dismiss(false);
    assert!(s.panel().is_none());
}

#[test]
fn manual_result_has_no_selection_ticket_and_rejects_late_events_in_both_directions() {
    let mut s = Session::default();
    let auto = start(&mut s, 3., "private", Instant::now());
    let manual = s.manual(CursorAnchor { x: 100., y: 300. });
    assert!(s.panel().unwrap().manual);
    assert!(s.monitored().is_none() && s.target().is_none());
    assert!(s.chunk(part(auto, "old", true)).is_none() && !s.close(auto));
    s.chunk(part(manual, "manual", true)).unwrap();
    assert_eq!(s.copy(manual), Some("manual"));
    let next = start(&mut s, 8., "different", Instant::now());
    assert!(!s.panel().unwrap().manual);
    assert!(s.copy(manual).is_none() && !s.close(manual));
    assert!(s.update(manual, |_| panic!("old callback")).is_none());
    assert_eq!(s.monitored().unwrap().id, next);
}

#[test]
fn only_complete_current_output_can_be_copied_or_acknowledged() {
    let mut s = Session::default();
    let now = Instant::now();
    let a = start(&mut s, 5., "source", now);
    s.chunk(part(a, "abc", false)).unwrap();
    assert!(s.copy(a).is_none());
    assert!(s.chunk(part(a, "ab", true)).is_none());
    assert!(s.chunk(part(a, "xyz", true)).is_none());
    s.chunk(part(a, "abcd", true)).unwrap();
    assert_eq!(s.copy(a), Some("abcd"));
    assert!(s.chunk(part(a, "abcde", true)).is_none());
    assert!(s.close(a));
    assert!(s.copy(a).is_none());
}

#[test]
fn cancelling_a_delayed_stream_wakes_the_waiter_without_a_fragment() {
    let (sender, receiver) = mpsc::channel();
    let job = mock::Stream::start(sender, 1, "模拟", Duration::from_secs(5));
    drop(job);
    assert!(matches!(
        receiver.recv_timeout(Duration::from_secs(1)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    ));
}

#[test]
fn foreground_revalidation_rejects_changed_text_or_access_loss() {
    let mut s = Session::default();
    let token = offer(&mut s, 1., "hello");
    assert!(s.still_valid(token, Some("hello")));
    assert!(!s.still_valid(token, Some("different")));
    assert!(!s.still_valid(token, None));
    s.dismiss(true);
    assert!(s.accept(token).is_none());
}
