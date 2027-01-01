//! Local fixtures. No provider, account, history or transport configuration.
use crate::Event;
use std::{
    sync::mpsc::{self, Sender},
    thread,
    time::{Duration, Instant},
};

const ZH: &str = "松林上空，夜色泛起绿光。\n一束微光越过山脊，映在湖面上。";
const EN: &str =
    "The night sky turns green above the pines.\nA pale ribbon of light crosses the hills.";
const ZH_LONG: &str = concat!(
    "松林上空，夜色泛起绿光。\n一束微光越过山脊，映在湖面上。\n",
    "岸边的小船缓缓靠近栈桥。\n远处的树梢还留着最后一抹暮色。\n",
    "微风吹动芦苇，打破了水面的平静。\n细碎的波纹从近岸一直延伸到湖心。\n",
    "沿着小路往前走，能看到一间木屋。\n窗台上放着一杯还冒着热气的茶。\n",
    "有人在门前点了一盏小灯。\n夜色很深，山谷里已经安静下来。\n",
    "我回头望向湖面，最后一颗星星\n在晨光里渐渐隐去。"
);
const EN_LONG: &str = concat!(
    "The night sky turns green above the pines.\nA pale ribbon of light crosses the hills.\n",
    "A boat slowly drifts up to the pier.\nThe treetops still catch the last light.\n",
    "Reeds stir along the water's edge.\nRipples reach the middle of the lake.\n",
    "A small cabin stands beside the path.\nA cup of tea steams on the windowsill.\n",
    "Someone lights a lamp by the door.\nThe valley falls silent as night settles in.\n",
    "I look back across the water.\nThe last star fades into the morning."
);

pub fn sample(source: &str, long: bool) -> &'static str {
    let chinese = source
        .chars()
        .any(|c| matches!(c,'\u{3400}'..='\u{9fff}'|'\u{20000}'..='\u{2ffff}'));
    match (chinese, long) {
        (true, true) => EN_LONG,
        (true, false) => EN,
        (false, true) => ZH_LONG,
        (false, false) => ZH,
    }
}

#[derive(Clone, Copy)]
pub struct Chunk {
    pub token: u64,
    pub prefix: &'static str,
    pub done: bool,
}

/// Dropping the only sender interrupts both the initial latency and inter-chunk waits.
pub struct Stream {
    _cancel: Sender<()>,
}

impl Stream {
    pub fn start(events: Sender<Event>, token: u64, text: &'static str, delay: Duration) -> Self {
        let (tx, cancel) = mpsc::channel();
        thread::spawn(move || {
            // Anchor the stream to a monotonic clock; scheduler jitter on
            // Windows must not accumulate once per character.
            let mut next = Instant::now() + delay;
            for (at, ch) in text.char_indices() {
                if cancel.recv_timeout(next.saturating_duration_since(Instant::now()))
                    != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    return;
                }
                next += Duration::from_millis(if ch.is_ascii() { 13 } else { 32 });
                let end = at + ch.len_utf8();
                if events
                    .send(Event::Chunk(Chunk {
                        token,
                        prefix: &text[..end],
                        done: end == text.len(),
                    }))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self { _cancel: tx }
    }
}
