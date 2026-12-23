//! Easel's pictures on this machine's adapter, read back (LLP 1183.006 B7, B8):
//! the first frame shown holds every row of `start`, written to the device under a
//! bound smaller than the picture before it; a window that is resized or loses
//! its acquire while `start` arrives draws nothing until it has arrived; and a
//! rebuilt device draws what it drew, from the pixels the sprites keep for the
//! session's life. Not run without an adapter.

use exact_game_asset_bake::{bake_dir, Seeds};
use exact_game_core::authoring::describe;
use exact_game_easel::{window, Easel, ASSETS};
use exact_game_native::{
    held, Command, Display, Event, Got, Gpu, Next, Note, Seed, Shown, Time, World, VIEW,
};
use exact_gpu_device::Frame;
use exact_gpu_wgpu::Presented;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a test asks of the display, and what it read back of each frame shown.
#[derive(Default)]
struct Board {
    /// Lose the device at the next frame.
    lose: bool,
    /// Frames given to the display, uploads and draws alike.
    shows: usize,
    /// The frames, counted from one, whose submission loses the device before it
    /// is shown, and those after which it is lost.
    before: Vec<usize>,
    after: Vec<usize>,
    /// What the next acquires come to; a device lost there is lost.
    acquires: VecDeque<Presented>,
    pictures: Vec<Vec<u8>>,
    /// The frame, counted from one, that showed the first picture.
    first: Option<usize>,
}

/// The GPU display, every frame that presents read back.
struct Lossy {
    gpu: Gpu,
    board: Arc<Mutex<Board>>,
}

impl Display for Lossy {
    fn compiles_source(&self) -> bool {
        self.gpu.compiles_source()
    }
    fn show(&mut self, frame: Frame, _: bool) -> Result<Shown, String> {
        let (before, after) = {
            let mut board = self.board.lock().unwrap();
            board.shows += 1;
            let n = board.shows;
            let before = std::mem::take(&mut board.lose) || board.before.contains(&n);
            (before, board.after.contains(&n))
        };
        if before {
            self.gpu.device().simulate_loss();
        }
        let shown = self.gpu.show(frame, true)?;
        if after {
            self.gpu.device().simulate_loss();
        }
        match shown {
            Shown::Done(Some(picture)) => {
                let mut board = self.board.lock().unwrap();
                board.first = board.first.or(Some(board.shows));
                board.pictures.push(picture);
                Ok(Shown::Done(None))
            }
            shown => Ok(shown),
        }
    }
    fn resize(&mut self, pixels: [u32; 2]) -> Result<(), String> {
        self.gpu.resize(pixels)
    }
    fn paced(&self) -> bool {
        false
    }
    fn acquire(&mut self) -> Result<Presented, String> {
        let acquired = self.board.lock().unwrap().acquires.pop_front();
        if acquired == Some(Presented::Device) {
            self.gpu.device().simulate_loss();
        }
        Ok(acquired.unwrap_or(Presented::Shown))
    }
    fn describe(&self) -> String {
        self.gpu.describe()
    }
}

/// Easel's assets baked into a directory of their own.
fn baked(tag: &str) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("easel-gpu-{}-{tag}", std::process::id()));
    let mut d = describe::<Easel, ()>()?;
    d.declare(ASSETS);
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    bake_dir(&assets, &dir, d.assets, vec![], d.hz, Seeds::default()).map_err(|e| e.join("\n"))?;
    Ok(dir)
}

/// A world of Easel on the GPU display, its layers written `bound` bytes a frame
/// and a step, not yet arrived; and the display's board.
fn world(tag: &str, seed: Option<Seed>, bound: u32) -> Result<(World, Arc<Mutex<Board>>), String> {
    let mut session = window(baked(tag)?).start.session(seed)?;
    session.attach(VIEW, [64.0, 64.0], 1.0)?;
    session.layer_bound(bound)?;
    let board = Arc::new(Mutex::new(Board::default()));
    let gpu = Gpu::offscreen([64, 64])?;
    let display = Lossy {
        gpu,
        board: board.clone(),
    };
    let world = World::new(session, None, Box::new(display))?.seeded(seed);
    Ok((world, board))
}

/// Turns until the world rests: enough for `start` and a replay of every array
/// a bound a turn.
fn settle(world: &mut World, now: &mut Duration) -> Result<(), String> {
    for _ in 0..400 {
        *now += Duration::from_nanos(16_666_667);
        if world.turn(*now)? == Next::Wait {
            return Ok(());
        }
    }
    Err("the world did not come to rest".into())
}

/// Each picture shown.
fn pictures(board: &Arc<Mutex<Board>>) -> Vec<Vec<u8>> {
    board.lock().unwrap().pictures.clone()
}

/// The keeper's pixels in a picture.
fn keeper(picture: &[u8]) -> usize {
    picture
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0].max(p[2]) > 150)
        .count()
}

fn adapter(test: &str) -> bool {
    let found = Gpu::offscreen([4, 4]).is_ok();
    if !found {
        eprintln!("NOT RUN: {test}: this machine has no adapter");
    }
    found
}

/// The first picture shown and the last, after turns under a bound of a
/// quarter of the keeper's sheet.
fn first_and_settled(seed: Option<Seed>) -> Result<(Vec<u8>, Vec<u8>), String> {
    let (mut world, board) = world(&format!("first-{seed:?}"), seed, 1024)?;
    settle(&mut world, &mut { Duration::ZERO })?;
    let shown = pictures(&board);
    let first = shown.first().cloned().ok_or("nothing was drawn")?;
    Ok((first, shown.last().cloned().ok_or("nothing was drawn")?))
}

#[test]
fn the_first_frame_shown_holds_all_of_start_on_the_device() {
    if adapter("the_first_frame_shown_holds_all_of_start_on_the_device") {
        let (first, settled) = first_and_settled(None).unwrap();
        assert!(keeper(&settled) > 0, "the keeper is drawn");
        assert!(first == settled, "the first frame shows part of the keeper");
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_a_world_shown_once_start_is_copied_shows_part_of_it() {
    if adapter("seeded_a_world_shown_once_start_is_copied_shows_part_of_it") {
        let (first, settled) = first_and_settled(Some(Seed::OpensAtCopy)).unwrap();
        assert!(first != settled, "the seed's first frame holds the keeper");
    }
}

/// A clock that moves as the world waits, the events given at the waits
/// counted, and no sender left after `end` waits.
struct Script {
    now: Duration,
    waits: u32,
    events: Vec<(u32, Event)>,
    end: u32,
}

impl Time for Script {
    fn now(&mut self) -> Duration {
        self.now
    }
    fn wait(&mut self, _: &Receiver<Event>, wait: Duration) -> Got {
        self.waits += 1;
        if let Some(at) = self.events.iter().position(|(at, _)| *at <= self.waits) {
            return Ok(self.events.remove(at).1);
        }
        if self.waits > self.end {
            return Err(RecvTimeoutError::Disconnected);
        }
        self.now += wait.min(Duration::from_millis(16));
        Err(RecvTimeoutError::Timeout)
    }
}

/// A window's loop while `start` arrives under a quarter of the sheet a step: a
/// size event as the window opens and another after the first turn, and the
/// acquires `acquires` come to. The note it ends with and what it showed.
fn opened(seed: Option<Seed>, acquires: &[Presented]) -> Result<(Note, Vec<Vec<u8>>), String> {
    let (mut world, board) = world(&format!("opened-{seed:?}-{acquires:?}"), seed, 1024)?;
    board.lock().unwrap().acquires.extend(acquires);
    let size = || Event::Size([64, 64], 1.0);
    let script = Script {
        now: Duration::ZERO,
        waits: 0,
        events: vec![(1, size()), (3, size())],
        end: 200,
    };
    let (_events, rx) = std::sync::mpsc::channel();
    let note = world.run_by(rx, script);
    Ok((note, pictures(&board)))
}

/// What a window that opens with `acquires` while `start` arrives shows: it
/// stops for nothing, and its first frame holds the keeper whole.
fn opens(acquires: &[Presented]) {
    let (note, shown) = opened(None, acquires).unwrap();
    assert!(matches!(note, Note::Closed(_)), "{acquires:?}: {note:?}");
    let first = shown
        .first()
        .expect("a frame is drawn once start has arrived");
    assert!(
        keeper(first) > 0,
        "{acquires:?}: the first frame holds the keeper"
    );
    assert!(
        first == shown.last().unwrap(),
        "{acquires:?}: the first frame is whole"
    );
}

#[test]
fn a_window_resized_while_start_arrives_draws_once_it_has_arrived() {
    if adapter("a_window_resized_while_start_arrives_draws_once_it_has_arrived") {
        opens(&[]);
    }
}

#[test]
fn a_window_whose_acquire_is_lost_while_start_arrives_draws_once_it_has_arrived() {
    if adapter("a_window_whose_acquire_is_lost_while_start_arrives_draws_once_it_has_arrived") {
        opens(&[Presented::Shown, Presented::Lost]);
        opens(&[Presented::Shown, Presented::Device]);
    }
}

#[test]
#[cfg(debug_assertions)]
fn seeded_an_owed_frame_drawn_while_start_arrives_stops_the_window() {
    if adapter("seeded_an_owed_frame_drawn_while_start_arrives_stops_the_window") {
        let (note, _) = opened(Some(Seed::DrawsArriving), &[]).unwrap();
        assert!(
            matches!(&note, Note::Stopped(m) if m.contains("E0171")),
            "{note:?}"
        );
    }
}

/// The keeper drawn, the device lost, the keeper drawn again: both pictures.
fn rebuilt(seed: Option<Seed>) -> Result<(Vec<u8>, Vec<u8>), String> {
    let (mut world, board) = world(&format!("rebuilt-{seed:?}"), seed, 1 << 20)?;
    let mut now = Duration::ZERO;
    world.arrive()?;
    settle(&mut world, &mut now)?;
    let before = pictures(&board)
        .last()
        .cloned()
        .ok_or("nothing was drawn")?;
    board.lock().unwrap().lose = true;
    world.apply(Event::Size([64, 64], 1.0))?;
    settle(&mut world, &mut now)?;
    let after = pictures(&board)
        .last()
        .cloned()
        .ok_or("nothing was drawn")?;
    Ok((before, after))
}

#[test]
fn a_rebuilt_device_draws_the_picture_it_drew() {
    if adapter("a_rebuilt_device_draws_the_picture_it_drew") {
        let (before, after) = rebuilt(None).unwrap();
        assert!(keeper(&before) > 0, "the keeper is drawn");
        assert!(
            before == after,
            "the picture after a rebuilt device differs"
        );
    }
}

/// The seed rebuilds the device whole but its layers: the pixels the sprites
/// kept are not written again, and the keeper is gone.
#[test]
#[cfg(debug_assertions)]
fn seeded_a_device_rebuilt_without_its_layers_replayed_loses_the_keeper() {
    if adapter("seeded_a_device_rebuilt_without_its_layers_replayed_loses_the_keeper") {
        let (before, after) = rebuilt(Some(Seed::LayersNotReplayed)).unwrap();
        assert!(keeper(&before) > 0, "the keeper is drawn");
        assert!(before != after, "the seed draws the keeper again");
    }
}

/// The pictures a window shows when the device is lost before the frames
/// `before` are shown and after the frames `after` are, under a quarter of the
/// keeper's sheet a frame, and the frame that showed the first.
fn losing_at(seed: Option<Seed>, before: &[usize], after: &[usize]) -> (Vec<Vec<u8>>, usize) {
    // Tests run at once: each bakes into a directory of its own.
    let test = std::thread::current()
        .name()
        .unwrap_or("")
        .replace("::", "-");
    let tag = format!("losing-{seed:?}-{before:?}-{after:?}-{test}");
    let (mut world, board) = world(&tag, seed, 1024).unwrap();
    {
        let mut board = board.lock().unwrap();
        (board.before, board.after) = (before.to_vec(), after.to_vec());
    }
    settle(&mut world, &mut { Duration::ZERO }).unwrap();
    let first = board.lock().unwrap().first.unwrap_or(0);
    (pictures(&board), first)
}

fn losing(seed: Option<Seed>, before: &[usize], after: &[usize]) -> Vec<Vec<u8>> {
    losing_at(seed, before, after).0
}

/// The uploads of `start` under a quarter of the keeper's sheet a frame: the
/// first draw is the frame after them.
fn uploads() -> usize {
    losing_at(None, &[], &[]).1 - 1
}

/// The first picture shown after losses is the settled one, the keeper whole.
fn whole_after(before: &[usize], after: &[usize]) {
    let shown = losing(None, before, after);
    let first = shown.first().expect("a frame is shown");
    assert!(
        keeper(first) > 0,
        "{before:?} {after:?}: the keeper is drawn"
    );
    assert!(
        first == shown.last().unwrap(),
        "{before:?} {after:?}: the first frame shown lacks part of start"
    );
}

#[test]
fn a_device_lost_by_the_upload_that_ends_start_is_written_whole_again() {
    if adapter("a_device_lost_by_the_upload_that_ends_start_is_written_whole_again") {
        whole_after(&[uploads()], &[]);
    }
}

#[test]
fn a_device_lost_once_start_is_written_and_before_its_first_frame_is_written_whole_again() {
    if adapter(
        "a_device_lost_once_start_is_written_and_before_its_first_frame_is_written_whole_again",
    ) {
        whole_after(&[], &[uploads()]);
    }
}

#[test]
fn a_device_lost_on_the_first_draw_is_written_whole_before_a_frame_is_shown() {
    if adapter("a_device_lost_on_the_first_draw_is_written_whole_before_a_frame_is_shown") {
        let draw = uploads() + 1;
        whole_after(&[draw], &[]);
        whole_after(&[draw, draw + 1], &[]);
    }
}

/// The seed rebuilds the device with the gate open: the first frame after the
/// loss writes one bound of the replay, and shows part of the keeper.
#[test]
#[cfg(debug_assertions)]
fn seeded_a_rebuild_that_leaves_the_gate_open_shows_part_of_start() {
    if adapter("seeded_a_rebuild_that_leaves_the_gate_open_shows_part_of_start") {
        let shown = losing(Some(Seed::RebuildLeavesGateOpen), &[uploads() + 1], &[]);
        assert!(
            shown.first() != shown.last(),
            "the seed's first frame is whole"
        );
    }
}

/// The pictures a held run in a window shows, the device lost before the frames
/// `before` are shown: frame 1 is `start`'s upload, 2 the run's one draw.
fn held_losing(before: &[usize]) -> Result<Vec<Vec<u8>>, String> {
    let board = Board {
        before: before.to_vec(),
        ..Board::default()
    };
    let board = Arc::new(Mutex::new(board));
    let display = Lossy {
        gpu: Gpu::offscreen([64, 64])?,
        board: board.clone(),
    };
    let command = Command {
        held: true,
        size: Some([64.0, 64.0]),
        ..Command::default()
    };
    let (_events, rx) = std::sync::mpsc::channel();
    let display = Some((Box::new(display) as Box<dyn Display>, &rx));
    let options = window(baked(&format!("held-{before:?}"))?);
    held::run_on(&options, &command, display, &mut Instant::now())?;
    Ok(pictures(&board))
}

#[test]
fn a_held_run_whose_draw_loses_the_device_writes_start_again_and_shows_it_whole() {
    if adapter("a_held_run_whose_draw_loses_the_device_writes_start_again_and_shows_it_whole") {
        let unlost = held_losing(&[]).unwrap();
        for before in [&[2][..], &[2, 3]] {
            let shown = held_losing(before).unwrap();
            assert_eq!(shown.len(), 1, "{before:?}: one frame is shown");
            assert!(keeper(&shown[0]) > 0, "{before:?}: the keeper is drawn");
            assert!(shown == unlost, "{before:?}: the frame shown differs");
        }
    }
}
