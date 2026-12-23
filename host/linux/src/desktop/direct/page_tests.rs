//! A window driven by a real worker, without a display.
use super::display::Travel;
use super::interaction::Amount;
use super::{damage::Region, *};

struct Window {
    host: Model,
    pages: Vec<u8>,
    shown: Option<usize>,
    task: Option<std::thread::JoinHandle<Result<(), String>>>,
}

const SIZE: (u32, u32) = (320, 240);
const PAGES: usize = 3;

impl Window {
    fn open(source: &str, scale: u32) -> Self {
        let plan = contract::compile(source).unwrap();
        assert!(supports(&plan));
        let (wake, woken) = UnixStream::pair().unwrap();
        let waker = Arc::new(Signal(wake)).into();
        woken
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let (input, events) = mpsc::channel();
        let (frames, pages) = unbounded();
        let desk = desk::Desk::default();
        let font = font(Some(desk.face.clone()));
        let channels = worker::Channels {
            opening: None,
            open_web: Box::new(|_| {}),
            scale: 1,
            whole: true,
            drain_on_close: false,
            system: Default::default(),
            entry: LaunchUrl::default(),
            #[cfg(feature = "commands")]
            commands: false,
            #[cfg(feature = "commands")]
            port: None,
            frames,
            input: input.clone(),
            events,
        };
        let start = worker::work::<false, (), ()>(plan, false, Default::default(), |_| {
            Ok(Default::default())
        });
        let mut host = Model::new("Test", desk, pages, input, (woken, waker));
        host.resize(SIZE.0, SIZE.1, scale).unwrap();
        let mut window = Self {
            host,
            pages: Vec::new(),
            shown: None,
            task: Some(thread::spawn(move || start(font, channels))),
        };
        window.next();
        window
    }

    /// Wait for the next frame the worker sends.
    fn arrive(&mut self) {
        use std::io::Read;
        self.host.receive().unwrap();
        while self.host.next.is_none() {
            let _ = (&self.host.woken).read(&mut [0; 64]).expect("no frame");
            self.host.receive().unwrap();
        }
    }

    /// Show the next frame the worker sends.
    fn next(&mut self) {
        self.arrive();
        self.host.turn().unwrap();
        self.paint();
    }

    // Paint what changed, and check it against painting everything.
    fn paint(&mut self) -> Option<Region> {
        let (w, h) = self.host.physical().unwrap();
        let bytes = (w * h * 4) as usize;
        if self.pages.len() != bytes * (PAGES + 1) {
            (self.pages, self.shown) = (vec![0; bytes * (PAGES + 1)], None);
        }
        let free = self.shown.map_or(0, |i| (i + 1) % PAGES);
        let region = self.host.write(&mut self.pages, free, self.shown).unwrap();
        if region.as_ref().is_none_or(|r| !r.0.is_empty()) {
            self.shown = Some(free);
        }
        self.host.write(&mut self.pages, PAGES, None).unwrap();
        let shown = self.shown.unwrap() * bytes;
        let (page, whole) = (
            &self.pages[shown..shown + bytes],
            &self.pages[PAGES * bytes..],
        );
        if page != whole {
            let at = page.iter().zip(whole).position(|(a, b)| a != b).unwrap() / 4;
            panic!("stale pixel at {}, {}", at as u32 % w, at as u32 / w);
        }
        self.host.present().unwrap();
        region
    }

    fn click(&mut self, x: f32, y: f32) {
        self.host.press(x, y, true);
        self.host.press(x, y, false);
        self.paint();
        self.next();
    }

    fn pixel(&self, x: usize, y: usize) -> u32 {
        let (w, h) = self.host.physical().unwrap();
        let at = (self.shown.unwrap() * (w * h) as usize + y * w as usize + x) * 4;
        u32::from_ne_bytes(self.pages[at..at + 4].try_into().unwrap()) & 0xffffff
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = self.host.input.send(Action::End);
        let ended = self.task.take().unwrap().join();
        if !thread::panicking() {
            ended.unwrap().unwrap();
        }
    }
}

const CARDS: &str = r##"component App
  state liked = false
  state wide = false
  action like
    liked = !liked
  action widen
    wide = !wide
  view
    column width="100%" height="100%" background-color="#f0f0f4"
      row width="100%" height=40 gap=8 padding=8 box-sizing="border-box" background-color="#ffffff"
        button appearance="none" press=like width=60 height=24 border-radius=12 background-color=(liked ? "#cc2244" : "#dddddd")
          text (liked ? "Liked" : "Like") font-size=12 color=(liked ? "#ffffff" : "#222222")
        button appearance="none" press=widen width=60 height=24 background-color="#dde8ff"
          text "Widen" font-size=12 color="#113355"
      scroll flex=1 min-height=0 width="100%"
        column width="100%" padding=10 gap=10 box-sizing="border-box"
          for n in [0, 1, 2, 3, 4, 5, 6, 7] key=n
            column width=(wide ? "100%" : "80%") padding=10 gap=6 border-radius=12 border-style="solid" border-width=1 border-color="#c0c0cc" background-color="#ffffff" box-sizing="border-box"
              text `Card ${n} title` font-size=15 font-weight=700 color="#111111"
              text "Some words that wrap onto a second line in a narrow card" font-size=12 line-height=1.5 color="#445566"
              row height=20 width=80 border-radius=10 overflow="hidden" opacity=0.6 background-color="#335577"
                view width=40 height=20 background-color="#ff8800"
"##;

#[test]
fn seeded_partial_painting_leaves_the_pixels_of_a_full_repaint() {
    // The second scale rounds the window to a wider buffer.
    for scale in [ONE, ONE * 5 / 4, 2 * ONE] {
        let mut window = Window::open(CARDS, scale);
        window.click(30., 20.);
        window.click(100., 20.);
        for y in [7., 60., 200., 1000., -300., -2000.] {
            let travel = Travel {
                pixels: y,
                ..Travel::default()
            };
            window.host.wheel(100., 150., travel);
            window.paint();
        }
        window.host.bars = None;
        window.paint();
        window.host.resize(280, 200, scale).unwrap();
        window.next();
    }
}

#[test]
fn seeded_a_click_repaints_its_button_alone() {
    let mut window = Window::open(CARDS, ONE);
    assert_eq!(window.pixel(12, 20), 0xdddddd);
    window.host.press(30., 20., true);
    window.host.press(30., 20., false);
    while window.host.ack.is_none() {
        window.host.receive().unwrap();
        window.host.turn().unwrap();
        thread::yield_now();
    }
    let region = window.paint().unwrap();
    assert_eq!(region.0, [Rect::new(8, 8, 60, 24)]);
    assert_eq!(window.pixel(12, 20), 0xcc2244);
}

#[test]
fn seeded_labels_select_by_drag_and_by_repeated_clicks() {
    let mut window = Window::open(CARDS, ONE);
    let (x, y) = (24., 68.);
    window.host.press(x, y, true);
    window.host.extend_selection(300., y);
    window.host.press(300., y, false);
    assert_eq!(window.host.selected_text(), Some("Card 0 title"));
    window.paint();
    // The drag began with one click. A second takes the word, a third the label.
    for expected in [Some("Card"), Some("Card 0 title"), None] {
        window.host.press(x, y, true);
        window.host.press(x, y, false);
        assert_eq!(window.host.selected_text(), expected);
        window.paint();
    }
    // Text inside a button belongs to the button.
    assert!(window.host.selectable(30., 20.).is_none());
}

const FORM: &str = r##"component App
  state title = ""
  state tab = 0
  state noted = false
  action retitle(v: string)
    title = v
  action first
    tab = 0
  action second
    tab = 1
  action note
    noted = true
    focus("name")
  view
    column width="100%" background-color="#ffffff"
      input id="name" aria-label="Name" value=title input=retitle width=200 height=30 background-color="#eeeeee"
      row role="tablist" width="100%" height=30
        button role="tab" appearance="none" press=first width=60 height=30 background-color=(tab == 0 ? "#112233" : "#ddeeff")
          text "One"
        button role="tab" appearance="none" press=second width=60 height=30 background-color=(tab == 1 ? "#112233" : "#ddeeff")
          text "Two"
      view width="100%" height=300 background-color="#556677"
      button appearance="none" press=note width=60 height=30 background-color="#ccddee"
        text "Note"
      text (noted ? "Noted just now" : "Waiting") height=20 width="100%"
"##;

#[test]
fn seeded_a_page_taller_than_its_window_scrolls_to_what_takes_the_focus() {
    let mut window = Window::open(FORM, ONE);
    assert_eq!(window.pixel(10, 5), 0xeeeeee);
    window.host.scroll_by(10., 100., Amount::Pixels(2000.));
    window.paint();
    let end = 410 - SIZE.1 as usize;
    assert_eq!(window.pixel(100, 359 - end), 0x556677);
    assert_eq!(window.pixel(2, 361 - end), 0xccddee);
    // The label's text changes with the press, so its selection ends.
    let label = (10., (400 - end) as f32);
    for down in [true, false, true, false] {
        window.host.press(label.0, label.1, down);
    }
    assert_eq!(window.host.selected_text(), Some("Waiting"));
    window.paint();
    let clicks = window.host.selection;
    window.host.press(10., (375 - end) as f32, true);
    window.host.selection = clicks;
    window.host.press(10., (375 - end) as f32, false);
    window.next();
    assert_eq!(window.host.selected_text(), None);
    assert!(window.host.editor.is_some());
    assert_eq!(window.pixel(10, 5), 0xeeeeee);
}

#[test]
fn seeded_arrow_keys_choose_the_next_tab() {
    let mut window = Window::open(FORM, ONE);
    let stroke = |symbol| keyboard::Key {
        symbol,
        text: None,
        shift: false,
        control: false,
        reserved: false,
    };
    const TAB: u32 = 0xff09;
    const RIGHT: u32 = 0xff53;
    window.host.stroke(stroke(TAB), 0, false);
    window.host.stroke(stroke(TAB), 0, false);
    window.paint();
    assert_eq!(window.pixel(70, 35), 0xddeeff);
    for expected in [0x112233, 0xddeeff] {
        window.host.stroke(stroke(RIGHT), 0, false);
        window.next();
        assert_eq!(window.pixel(70, 35), expected);
    }
}

const PINNED: &str = r##"component App
  state picked = -1
  action pick(n: number)
    picked = n
  view
    scroll width="100%" height="100%"
      column width="100%"
        view position="sticky" top=0 width="100%" height=20 background-color="#aa0000"
        view position="sticky" top=0 width="100%" height=20 background-color=(picked == 0 ? "#0000aa" : "#aaaa00")
        for n in [0, 1, 2, 3, 4, 5, 6, 7] key=n
          button appearance="none" press=pick(n) width="100%" height=60 background-color="#00aa00"
            text `Row ${n}`
"##;

#[test]
fn seeded_a_pinned_heading_stays_over_the_rows_that_pass_it() {
    let mut window = Window::open(PINNED, ONE);
    window.host.scroll_by(10., 100., Amount::Pixels(70.));
    window.paint();
    // The later of two headings at the same place is the one that shows.
    assert_eq!(window.pixel(300, 10), 0xaaaa00);
    assert_eq!(window.pixel(300, 60), 0x00aa00);
}

#[test]
fn seeded_a_click_lands_on_what_the_page_showed_before_it_scrolled() {
    let mut window = Window::open(PINNED, ONE);
    window.host.scroll_by(10., 100., Amount::Pixels(60.));
    window.click(10., 70.);
    assert_eq!(window.pixel(300, 10), 0x0000aa);
}

#[test]
fn seeded_input_belongs_to_the_page_on_display() {
    let mut window = Window::open(CARDS, ONE);
    window.host.press(30., 20., true);
    window.host.press(30., 20., false);
    window.paint();
    window.arrive();
    let liked = |host: &Model| host.frame.controls.iter().any(|c| c.title == "Liked");
    assert!(!liked(&window.host));
    window.host.turn().unwrap();
    assert!(liked(&window.host));
}
