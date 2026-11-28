//! ShopWatcher: frame in, shop events out. The only stateful piece; everything it calls is pure.

use super::align::{new_at_back, new_at_front};
use super::buttons::{StoreState, read_state};
use super::held::{Held, LineRead};
use super::layout::{self, Located, View};
use super::lines::{self, Line};
use super::names::{NameBook, same_name_key};
pub use super::observation::Observation;
use super::observation::balance_same;
use super::parse::{NO_NAME, parse_chat, parse_sale};
use super::scrollbar::{Thumb, thumb_position};
use super::soldlist::{self, Row};
use super::text::{self, bitmap_block};
use super::{ListKind, ShopContext, ShopEvent, ShopStatus, chatlog};
use crate::geometry::scaled;
use crate::image::RgbImage;
use crate::market::catalog::Catalog;
use crate::scale_vote::ScaleVote;
use crate::vision::Mask;
use crate::vision::gaps::fill_gaps;
use crate::vision::hud::find_bar;
use std::sync::{Arc, Mutex};

/// Closing a store can look like the window vanishing or like it going back to its set-up buttons, and either can
/// also be a dialog dragged over it; only a change this long counts as closed.
pub const STORE_GONE_AFTER: f64 = 5.0;
/// A shop window not on screen at all for this long is closed. The game switching resolution, ratio or full screen
/// hides it for 15-30 s (seen live at 1440p) and brings back the same open store: with 5 s it was announced closed
/// and opened again. A store closed by its button is gone too, so its closing is announced this much later.
pub const STORE_VANISHED_AFTER: f64 = 60.0;
/// Consecutive frames that must agree before the store state is believed.
pub const STATE_FRAMES: u32 = 2;
/// OCR is touchy about margins: a chat read that fails to parse is retried with the next one.
const OCR_PADS: [usize; 3] = [4, 1, 8];
/// Tries at reading the counter's first value, and the owner's name, before giving up on this store.
const BASELINE_TRIES: u32 = 4;
const OWNER_TRIES: u32 = 8;
const MIN_OWNER_LETTERS: usize = 3;
/// Brightness levels the plate's mask is made at, and the readings that must agree on a name.
const OWNER_INK_LEVELS: [u8; 3] = [100, 120, 145];
const HUD_INK_LEVELS: [u8; 3] = [90, 110, 125];
const OWNER_VOTES: usize = 3;
/// The status bar's name, relative to its outline's top-left: (dx, dy, width, height). The job stands above it. The
/// name's panel is blank up to a divider 330 px from the outline at every scale, and the box reaches most of the way
/// there: the pixel font draws names wide ("Goodsdealer" is 111 px at 1366x768, and as wide in a capture of that
/// client resized to UI scale 0.9), and a box 110 px wide cut their last letters.
const HUD_NAME: (i32, i32, i32, i32) = (128, 78, 190, 20);
/// Its letters are crisp light grey on dark: these ink levels all keep them whole.
/// Looks at the chat log's first lines, and how many looks, for the owner's name in a larger font.
const OWNER_SPELLING_LINES: usize = 12;
const OWNER_SPELLING_TRIES: u32 = 3;
/// The counter is dark digits on white.
const DIGIT_INK: u8 = 150;
/// An event waits this long at most for OCR (the browser's first answers take seconds while it loads); then it is told
/// with what the font read: a sale with gaps in its name beats a sale lost, and a reader that never answers would
/// hold back every later event.
const HOLD_MAX_S: f64 = 30.0;

/// Glyph mask (true = ink) -> text; None while the text is still being read (the browser's OCR answers later).
pub type ReadText = Box<dyn FnMut(&Mask) -> Option<String> + Send>;

/// A read whose text is not in yet.
struct Pending;

/// The meso counter's number. It holds only digits, so letters OCR is known to confuse with them are read as those
/// digits ("5,ggo" for 5,990 at the smallest UI size); anything else leaves the number unknown, never wrong.
pub fn counter_value(text: &str) -> Option<i64> {
    let mut digits = String::new();
    for c in text.trim().chars() {
        match c {
            '0'..='9' => digits.push(c),
            'o' | 'O' | 'D' | 'Q' => digits.push('0'),
            'l' | 'I' | 'i' | '|' => digits.push('1'),
            'z' | 'Z' => digits.push('2'),
            's' | 'S' => digits.push('5'),
            'b' => digits.push('6'),
            'B' => digits.push('8'),
            'g' | 'q' => digits.push('9'),
            ',' | '.' | ' ' => {}
            _ => return None,
        }
    }
    digits.parse().ok()
}

/// `mask` with `pad` blank pixels around it.
fn padded(mask: &Mask, pad: usize) -> Mask {
    let mut out = Mask::new(mask.width + 2 * pad, mask.height + 2 * pad);
    for y in 0..mask.height {
        for x in 0..mask.width {
            out.set(x + pad, y + pad, mask.get(x, y));
        }
    }
    out
}

/// The scale to read a frame at, given this frame's measure and the scale the shop was last read at (`held`): the
/// held one while the measure agrees with it or the last seconds' measures have not settled elsewhere (the pointer
/// over a button, a tooltip over the chat page's edge). With nothing measured for that long (a new store, the game
/// switching resolution, which hides the window 15-30 s) a measure off the held scale is believed at once; one
/// within a pixel's jitter of it is still the held scale (a pointer over the buttons for a while must not forget the
/// lists).
pub(super) fn settle_scale(vote: &mut ScaleVote, held: Option<f32>, measured: f32, now: f64) -> f32 {
    let fresh = vote.recent(now) == 0;
    if fresh {
        vote.reset();
    }
    let settled = vote.push(measured, now);
    match held {
        Some(held) if layout::same_scale(measured, held) => held,
        Some(held) if !fresh => settled.filter(|&s| !layout::same_scale(s, held)).unwrap_or(held),
        _ => measured,
    }
}

/// Cloning a watcher copies its state and shares the reader.
#[derive(Clone)]
pub struct ShopWatcher {
    read: Arc<Mutex<ReadText>>,
    /// Where the shop was on the last frame that showed it.
    located: Option<Located>,
    /// Where the shop was when its lists were last read: a window back after frames without it (the game switching
    /// resolution or ratio) at another scale or place holds lists read another way.
    lists_at: Option<Located>,
    /// The scales the shop's markers measured over the last few seconds: one frame never rescales the shop.
    scale_vote: ScaleVote,
    last: Option<Observation>,
    /// Confirmed: STATE_FRAMES consecutive frames agreed; None = no shop window.
    state: Option<StoreState>,
    candidate: Option<StoreState>,
    candidate_frames: u32,
    /// What the status pill shows; settles over STATE_FRAMES frames like the state.
    status: ShopStatus,
    status_candidate: ShopStatus,
    status_frames: u32,
    // The shop's contents: a closed shop's lists mean nothing to the next one.
    sold: Option<Vec<Row>>,
    chat: Option<Vec<Line>>,
    /// Our store was seen being set up (None: it was not): the chat page as last seen then, empty when it was covered.
    /// The store's chat log starts at its owner entering, so what the first open look finds after that is news.
    set_up: Option<Vec<Line>>,
    balance: Option<RgbImage>,
    balance_value: Option<i64>,
    /// Tries made to read the counter's first value (it is read only to have something to compare with).
    baseline_tries: u32,
    /// The player who opened the store, read off the name plate, and the tries made.
    owner: Option<String>,
    owner_tries: u32,
    owner_reads: Vec<String>,
    hud_reads: Vec<String>,
    /// Tries made at settling the plate's spelling from the chat log (its first line is the owner entering).
    owner_spelling_tries: u32,
    owner_spelled: bool,
    /// A name known from elsewhere (the Character Info window): used for the spelling when the plate's reads agree
    /// with it up to case and look-alike letters.
    owner_hint: Option<String>,
    /// Balance changes seen while the Sold Items dialog was closed: sales not yet identified.
    unseen: usize,
    /// When our store stopped being open.
    away_since: Option<f64>,
    announced_closed: bool,
    was_open: bool,
    /// Every player's name is reported as its most-read spelling.
    names: NameBook,
    /// Item names read off the Sold Items list are matched against it: OCR drops and swaps letters.
    catalog: Option<Arc<Catalog>>,
    /// Events whose text is still being read, oldest first, with when they were seen (`held`).
    held: Vec<(f64, Held)>,
    /// Some of them are left after the last update.
    missing_text: bool,
    /// Lines already read by the shop's font.
    texts: text::Cache,
    /// What the last look saw and made of it, in words (`look`).
    look: String,
}

impl ShopWatcher {
    pub fn new(read: ReadText) -> Self {
        Self {
            read: Arc::new(Mutex::new(read)),
            located: None,
            lists_at: None,
            scale_vote: ScaleVote::default(),
            last: None,
            state: None,
            candidate: None,
            candidate_frames: 0,
            status: ShopStatus::Hidden,
            status_candidate: ShopStatus::Hidden,
            status_frames: 0,
            sold: None,
            chat: None,
            set_up: None,
            balance: None,
            balance_value: None,
            baseline_tries: 0,
            owner: None,
            owner_tries: 0,
            owner_reads: Vec::new(),
            hud_reads: Vec::new(),
            owner_spelling_tries: 0,
            owner_spelled: false,
            owner_hint: None,
            unseen: 0,
            away_since: None,
            announced_closed: false,
            was_open: false,
            names: NameBook::default(),
            catalog: None,
            held: Vec::new(),
            missing_text: false,
            texts: text::Cache::default(),
            look: String::new(),
        }
    }

    /// The items sold are named as the catalog names them when the read is close enough to one.
    pub fn set_catalog(&mut self, catalog: Arc<Catalog>) {
        self.catalog = Some(catalog);
    }

    /// What the name plate and the status bar have read as so far (for diagnosing a store whose owner is not found).
    pub fn owner_reads(&self) -> Vec<String> {
        self.hud_reads
            .iter()
            .map(|r| format!("hud:{r}"))
            .chain(self.owner_reads.iter().map(|r| format!("plate:{r}")))
            .collect()
    }

    /// A name for the owner known from elsewhere, to settle the plate's spelling (case and I/l are unclear there).
    pub fn suggest_owner(&mut self, name: Option<&str>) {
        self.owner_hint = name.map(str::to_string);
    }

    /// Whose store it is and what the counter last read.
    pub fn context(&self) -> ShopContext {
        // The plate's name is only given out once its spelling has been settled from the chat log (or that did not work
        // out in a few looks): it would be announced with its case wrong ("ShOpOwner") otherwise.
        let settled =
            self.owner.clone().filter(|_| self.owner_spelled || self.owner_spelling_tries >= OWNER_SPELLING_TRIES);
        ShopContext { owner: settled, balance: self.balance_value }
    }

    pub fn status(&self) -> ShopStatus {
        self.status
    }

    /// Events (a sale, a visitor) are waiting for their text after the last update: they come, in order, from a later
    /// update once it is read, so a caller whose reader answers later may look again soon.
    pub fn missing_text(&self) -> bool {
        self.missing_text
    }

    /// True while the shop window is on screen (the caller may poll faster then).
    pub fn sees_shop(&self) -> bool {
        self.located.is_some()
    }

    /// What the last update saw and why it reported what it did, in one line for a log: where the shop was, the
    /// store's state, each list (rows, live or scrolled, believed or not, what was new) and the status. The same
    /// words look after look while nothing changes, so a caller can log it only when it changes.
    pub fn look(&self) -> &str {
        &self.look
    }

    /// The store state the last looks agreed on (None: no shop window).
    pub fn store_state(&self) -> Option<StoreState> {
        self.state
    }

    /// The shop window's listing rows, for the market badges (`shop::listing_rows`): someone else's store, or ours.
    pub fn listing_page(&self, frame: &RgbImage) -> Option<crate::market::listings::follow::PageRead> {
        let located = self.located?;
        let state = self.state.filter(|s| *s != StoreState::Unknown)?;
        let view = View { frame, scale: located.scale };
        super::listing_rows::read_page(&view, located.anchors.enter?, state)
    }

    /// The UI scale the shop window is drawn at, measured off it (None while it is not on screen).
    pub fn scale(&self) -> Option<f32> {
        self.located.map(|l| l.scale)
    }

    fn reset(&mut self) {
        self.sold = None;
        self.chat = None;
        self.balance = None;
        self.balance_value = None;
        self.baseline_tries = 0;
        self.owner = None;
        self.owner_tries = 0;
        self.owner_reads.clear();
        self.hud_reads.clear();
        self.owner_spelling_tries = 0;
        self.owner_spelled = false;
        self.unseen = 0;
        self.away_since = None;
        self.announced_closed = false;
        self.was_open = false;
        self.names.clear();
    }

    /// Call with every captured client frame (any rate, any size: the shop measures the scale its UI is drawn at
    /// itself); returns what newly happened, oldest first.
    pub fn update(&mut self, frame: &RgbImage, now: f64) -> Vec<ShopEvent> {
        let seen = self.read_frame(frame, now);
        self.held.extend(seen.into_iter().map(|held| (now, held)));
        let events = self.release(now);
        self.missing_text = !self.held.is_empty();
        events.into_iter().map(|event| self.settle_names(event)).collect()
    }

    /// The held events that can be told now, oldest first. One still waiting for its text holds back those after it,
    /// whose reads are asked for meanwhile (the browser reads them all at once), so events are told in order.
    fn release(&mut self, now: f64) -> Vec<ShopEvent> {
        let mut events = Vec::new();
        let mut waiting = Vec::new();
        for (since, held) in std::mem::take(&mut self.held) {
            match self.read_held(&held, now - since >= HOLD_MAX_S) {
                Some(reads) if waiting.is_empty() => events.extend(self.tell(reads)),
                _ => waiting.push((since, held)),
            }
        }
        self.held = waiting;
        events
    }

    fn settle_names(&mut self, event: ShopEvent) -> ShopEvent {
        match event {
            ShopEvent::Sale { item, buyer, quantity, mesos, .. } => {
                let found = self.catalog.as_ref().and_then(|c| c.lookup(&item));
                let item_id = found.as_ref().and_then(|f| f.game_id());
                let item = found.map_or(item, |f| f.name.clone());
                ShopEvent::Sale { item, buyer: self.names.buyer(&buyer), quantity, mesos, item_id }
            }
            ShopEvent::PlayerEntered(name) => ShopEvent::PlayerEntered(self.names.entered(&name)),
            ShopEvent::PlayerLeft(name) => ShopEvent::PlayerLeft(self.names.left(&name)),
            other => other,
        }
    }

    fn read_frame(&mut self, frame: &RgbImage, now: f64) -> Vec<Held> {
        if frame.is_empty() {
            // Minimized or mid-resize: nothing to read, and nothing has closed.
            self.look = "empty frame (minimized?): no news".into();
            return Vec::new();
        }
        let before = self.located;
        let located = layout::measure(frame, before.as_ref()).map(|(marker, measured)| {
            let scale = settle_scale(&mut self.scale_vote, self.lists_at.map(|l| l.scale), measured, now);
            layout::place(frame, marker, scale, before.as_ref(), &soldlist::has_list)
        });
        if located.is_none() && before.is_some_and(|b| layout::window_remains(frame, &b)) {
            // Something covers the buttons (a tooltip, the pointer) but the window is still there: no news.
            self.look = "buttons not found, the chat page still where it was (covered?): no news".into();
            return Vec::new();
        }
        self.located = located;
        // Without it, a window back at a new scale after a frame without it compared its lists with the old scale's
        // and reported both lists lost (seen live switching 1440p default ratio to Ideal Ratio).
        self.forget_moved(before.or(self.lists_at));
        if located.is_some() {
            self.lists_at = located;
        }
        let Some(located) = located else {
            let events = self.follow_state(None, now);
            self.follow_status(None);
            self.last = None;
            self.set_up = None;
            self.look = match self.away_since.filter(|_| self.was_open) {
                Some(since) => format!(
                    "no shop window; our store counts as closed after {STORE_VANISHED_AFTER:.0} s of this, {:.0} s so far",
                    now - since
                ),
                None => "no shop window".into(),
            };
            return events.into_iter().map(Held::Event).collect();
        };
        let view = View { frame, scale: located.scale };
        let enter = located.anchors.enter.expect("a located shop has its ENTER anchor");
        let at = format!("shop at ({}, {}), scale {:.3}", located.marker.x, located.marker.y, located.scale);
        let reading = read_state(&view, enter);
        if reading == StoreState::Unknown {
            // Something covers the buttons: no news about the state.
            self.look = format!("{at}; buttons unreadable (covered?): no news");
            return Vec::new();
        }
        let mut events: Vec<Held> = self.follow_state(Some(reading), now).into_iter().map(Held::Event).collect();
        if self.state == Some(StoreState::Open) {
            self.read_owner(&view, enter);
        }
        let observation = self.observe(&view, enter);
        self.follow_status(Some(&observation));
        self.respell_owner_from_chat(&view, observation.chat.as_deref().unwrap_or(&[]));
        let previous = self.last.replace(observation.clone());
        let state = format!("{at}; buttons {reading:?}, store {:?}; status {:?}", self.state, self.status);
        let Some(previous) = previous else {
            self.look = format!("{state}; {}; first look: nothing to compare with", observation.describe());
            return events;
        };
        if self.state == Some(StoreState::NotOpen) && reading == StoreState::NotOpen {
            // Our store being set up: its chat page is where the open store's starts.
            let page = observation.chat.clone().filter(|_| observation.chat_live && observation.chat_agrees(&previous));
            match (page, &mut self.set_up) {
                (Some(page), set_up) => *set_up = Some(page),
                (None, set_up) => _ = set_up.get_or_insert_with(Vec::new),
            }
        } else if !matches!(self.state, Some(StoreState::NotOpen | StoreState::Open)) {
            self.set_up = None;
        }
        if self.state != Some(StoreState::Open) || Some(reading) != self.state {
            self.look = format!("{state}; {}; not our open store: lists not followed", observation.describe());
            return events;
        }
        let sold = if observation.sold_agrees(&previous) {
            let held = self.sold_events(&view, &observation);
            let told = describe_held(&held);
            events.extend(held);
            told
        } else {
            "changed since the last look: believed once the next look agrees".into()
        };
        let chat = if observation.chat_agrees(&previous) {
            let held = self.chat_events(&view, &observation);
            let told = describe_held(&held);
            events.extend(held);
            told
        } else {
            "changed since the last look: believed once the next look agrees".into()
        };
        let waiting =
            if self.held.is_empty() { String::new() } else { format!("; {} waiting for text", self.held.len()) };
        self.look = format!("{state}; {}; sold list: {sold}; chat: {chat}{waiting}", observation.describe());
        events
    }

    fn judge(&self, observation: Option<&Observation>) -> ShopStatus {
        let Some(observation) = observation else { return ShopStatus::Hidden };
        match self.state {
            None | Some(StoreState::Visiting) | Some(StoreState::Unknown) => ShopStatus::Hidden,
            Some(StoreState::NotOpen) => ShopStatus::NotOpen,
            Some(StoreState::Open) if self.located.is_some_and(|l| l.anchors.sold_x.is_none()) => {
                ShopStatus::NeedSoldWindow
            }
            Some(StoreState::Open) if observation.sold.is_none() || observation.chat.is_none() => ShopStatus::Covered,
            Some(StoreState::Open) if !(observation.sold_live && observation.chat_live) => ShopStatus::Scrolled,
            Some(StoreState::Open) => ShopStatus::Watching,
        }
    }

    fn follow_status(&mut self, observation: Option<&Observation>) {
        let judged = self.judge(observation);
        self.status_frames = if judged == self.status_candidate { self.status_frames + 1 } else { 1 };
        self.status_candidate = judged;
        if self.status_frames >= STATE_FRAMES {
            self.status = judged;
        }
    }

    /// Opening and closing of *our* store. Someone else's store, or a store being set up, is never 'open'.
    fn follow_state(&mut self, reading: Option<StoreState>, now: f64) -> Vec<ShopEvent> {
        self.candidate_frames = if reading == self.candidate { self.candidate_frames + 1 } else { 1 };
        self.candidate = reading;
        if self.candidate_frames >= STATE_FRAMES {
            self.state = reading;
        }
        let mut events = Vec::new();
        if self.state == Some(StoreState::Open) {
            self.away_since = None;
            if !self.was_open {
                if self.announced_closed {
                    self.reset(); // a new shop: start from scratch
                }
                self.was_open = true;
                events.push(ShopEvent::StoreOpened);
            }
        } else if self.was_open && !self.announced_closed {
            let since = *self.away_since.get_or_insert(now);
            let after = if self.state.is_none() { STORE_VANISHED_AFTER } else { STORE_GONE_AFTER };
            if now - since >= after {
                self.announced_closed = true;
                self.was_open = false;
                events.push(ShopEvent::StoreClosed);
            }
        }
        events
    }

    /// A dragged window shows the same content at new coordinates, but frames mid-drag read as garbage. A window
    /// drawn at another scale (the game resized) is a new layout for everything.
    fn forget_moved(&mut self, before: Option<Located>) {
        let (Some(before), Some(now)) = (before, self.located) else { return };
        let rescaled = before.scale != now.scale;
        if rescaled || (before.marker.x, before.marker.y) != (now.marker.x, now.marker.y) {
            (self.chat, self.balance, self.last) = (None, None, None);
        }
        if rescaled || (before.sold_box.is_some() && now.sold_box.is_some() && before.sold_box != now.sold_box) {
            (self.sold, self.last) = (None, None);
        }
    }

    pub(crate) fn observe(&self, view: &View<'_>, enter: layout::Point) -> Observation {
        let sold_x = self.located.and_then(|l| l.anchors.sold_x);
        let (sold, sold_live) = match sold_x {
            Some(sold_x) => {
                let (column, track) = layout::sold_scroll(sold_x);
                let thumb = thumb_position(view, column, track);
                (soldlist::read_rows(view, sold_x), matches!(thumb, Thumb::None | Thumb::Start))
            }
            None => (None, false),
        };
        let (column, track) = layout::chat_scroll(enter);
        let area = layout::balance(enter);
        Observation {
            sold,
            sold_live,
            balance: Some(view.crop(area)),
            balance_area: Some(area),
            chat: chatlog::read_lines(view, enter),
            chat_live: matches!(thumb_position(view, column, track), Thumb::None | Thumb::End),
        }
    }

    /// The sold list's part of an update at `now`, for tests that feed observations without a frame behind them.
    #[cfg(test)]
    pub(super) fn sold_update(&mut self, view: &View<'_>, obs: &Observation, now: f64) -> Vec<ShopEvent> {
        let seen = self.sold_events(view, obs);
        self.held.extend(seen.into_iter().map(|held| (now, held)));
        let events = self.release(now);
        self.missing_text = !self.held.is_empty();
        events
    }

    fn sold_events(&mut self, view: &View<'_>, obs: &Observation) -> Vec<Held> {
        let moved = self.balance.is_some() && !balance_same(&self.balance, &obs.balance);
        self.balance = obs.balance.clone();
        // The counter is read once when first seen, so that the first change has something to be measured against
        // (and the balance is known for a notification), and again whenever it moves (a held change sets it).
        if self.balance_value.is_none()
            && !moved
            && self.held.is_empty()
            && self.baseline_tries < BASELINE_TRIES
            && let Some(counter) = &obs.balance
            && let Ok(value) = self.read_counter(view, counter, obs.balance_area)
        {
            self.baseline_tries += 1;
            self.balance_value = value;
        }
        let counter = obs.balance.as_ref().filter(|_| moved).map(|b| self.counter_read(view, b, obs.balance_area));
        let Some(sold) = &obs.sold else {
            // The dialog is closed: the meso counter is the only sign of a sale.
            if !moved {
                return Vec::new();
            }
            self.unseen += 1;
            return vec![Held::Unseen { counter }];
        };
        if !obs.sold_live {
            return self.held_sales(view, &[], counter, false);
        }
        let rows: Vec<Row> = sold.iter().filter(|r| !r.is_total).cloned().collect();
        let known = self.sold.replace(rows.clone());
        let unseen = std::mem::take(&mut self.unseen);
        let Some(known) = known else {
            // First sight of the list: its newest rows are the sales that happened while it was closed (the dialog
            // may have opened in the very frame the counter changed).
            let fresh = (unseen + usize::from(moved)).min(rows.len());
            return self.held_sales(view, &rows[..fresh], counter, false);
        };
        let Some(added) = new_at_front(&known, &rows, soldlist::same) else {
            let mut held = self.held_sales(view, &[], counter, false);
            held.push(Held::Event(ShopEvent::LostSync(ListKind::Sold)));
            return held;
        };
        let ambiguous = added == 0 && moved && !known.is_empty() && known.iter().all(|r| soldlist::same(r, &known[0]));
        self.held_sales(view, &rows[..added], counter, ambiguous)
    }

    /// New rows (newest first, as listed) and the counter's reading as one held entry; none when there is nothing.
    fn held_sales(&self, view: &View<'_>, rows: &[Row], counter: Option<LineRead>, ambiguous: bool) -> Vec<Held> {
        if rows.is_empty() && counter.is_none() && !ambiguous {
            return Vec::new();
        }
        // Oldest first, so listeners see sales in the order they happened.
        let rows = rows.iter().rev().map(|row| row.lines.iter().map(|line| self.line_read(view, line)).collect());
        vec![Held::Sales { rows: rows.collect(), counter, ambiguous }]
    }

    /// The counter's new value set, and its change (None when either reading was not a number).
    fn commit_counter(&mut self, value: Option<i64>) -> Option<i64> {
        let before = self.balance_value;
        self.balance_value = value;
        Some(value? - before?)
    }

    /// The meso counter's number, read by OCR from the frame's own pixels (None when it is not a number).
    fn read_counter(
        &self,
        view: &View<'_>,
        balance: &RgbImage,
        area: Option<layout::Area>,
    ) -> Result<Option<i64>, Pending> {
        self.counter_of(&self.counter_read(view, balance, area), false).ok_or(Pending)
    }

    /// A counter reading's number (inner None: not a number); None while OCR's answer is pending.
    fn counter_of(&self, read: &LineRead, give_up: bool) -> Option<Option<i64>> {
        self.text_of(read, OCR_PADS[0], false, give_up).map(|text| counter_value(&text))
    }

    /// The meso counter as first seen, for the font or OCR to read.
    fn counter_read(&self, view: &View<'_>, balance: &RgbImage, area: Option<layout::Area>) -> LineRead {
        let exact = area.and_then(|area| self.texts.read_area(view, area, false));
        if let Some(read) = exact.as_ref().filter(|t| t.unknown == 0) {
            return LineRead::known(read.text.clone());
        }
        let ink = match area {
            Some(area) => lines::glyphs_at(view, area, false),
            None => {
                let gray = balance.to_gray();
                Mask {
                    width: gray.width,
                    height: gray.height,
                    bits: gray.data.iter().map(|&v| v < DIGIT_INK).collect(),
                }
            }
        };
        LineRead { exact: exact.map(|e| e.text), glyphs: Some(ink) }
    }

    /// Reads the owner's name until it comes out (OCR is touchy, and the browser's answers take a moment): from the
    /// status bar, where the character's name stands under their job in a clean light font, and failing that from the
    /// shop window's name plate (whose letters are anti-aliased into its blue, so their case is unreliable).
    fn read_owner(&mut self, view: &View<'_>, enter: layout::Point) {
        if self.owner.is_some() || self.owner_tries >= OWNER_TRIES {
            return;
        }
        // At Ideal Ratio the plate is the bitmap font, read exactly: no vote needed.
        if bitmap_block(view.scale).is_some()
            && let Some(read) = self.texts.read_area(view, layout::owner_name(enter), true)
            && read.unknown == 0
            && read.text.chars().filter(|c| c.is_alphanumeric()).count() >= MIN_OWNER_LETTERS
        {
            self.owner = Some(read.text);
            self.owner_spelled = true;
            return;
        }
        // A try counts once its reads are in: the browser's first answers take seconds (its OCR loads first).
        if let Some(area) = hud_name_area(view) {
            let Ok(reads) = self.read_name_area(view, area, HUD_INK_LEVELS) else { return };
            self.hud_reads.extend(reads);
            if let Some(name) = vote(&self.hud_reads, None) {
                self.owner = Some(name);
                self.owner_spelled = true; // the status bar spells it as the game does
                return;
            }
        }
        let Ok(reads) = self.read_name_area(view, layout::owner_name(enter), OWNER_INK_LEVELS) else { return };
        self.owner_tries += 1;
        self.owner_reads.extend(reads);
        self.owner = vote(&self.owner_reads, self.owner_hint.as_ref());
    }

    /// The readings of light text in `area` at each ink level and margin.
    fn read_name_area(&mut self, view: &View<'_>, area: layout::Area, levels: [u8; 3]) -> Result<Vec<String>, Pending> {
        let mut reads = Vec::new();
        let mut pending = false;
        for level in levels {
            let ink = lines::light_glyphs_at(view, area, level);
            if ink.width == 0 {
                continue;
            }
            for pad in OCR_PADS {
                // Every read is asked for, pending or not, so the browser reads them all at once.
                let Some(text) = self.ocr(&padded(&ink, pad)) else {
                    pending = true;
                    continue;
                };
                let text = text.trim().to_string();
                if text.chars().filter(|c| c.is_alphanumeric()).count() >= MIN_OWNER_LETTERS {
                    reads.push(text);
                }
            }
        }
        if pending { Err(Pending) } else { Ok(reads) }
    }

    fn ocr(&self, mask: &Mask) -> Option<String> {
        // A reader that panicked once is still usable: its cache holds plain text.
        let mut read = self.read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (*read)(mask)
    }

    /// A line's text: the shop's own font first (exact for every letter it knows, no OCR), OCR's letters only where
    /// the font has none ('?'), checked against the letters it is sure of. None while OCR's answer is pending.
    fn line_text(&self, view: &View<'_>, line: &Line, pad: usize) -> Option<String> {
        self.text_of(&self.line_read(view, line), pad, true, false)
    }

    /// A line as first seen: the font's reading, and the glyphs for OCR when the font did not know every letter.
    fn line_read(&self, view: &View<'_>, line: &Line) -> LineRead {
        match line.source.and_then(|(area, _)| self.texts.read_area(view, area, false)) {
            Some(read) if read.unknown == 0 => LineRead::known(read.text),
            exact => LineRead { exact: exact.map(|e| e.text), glyphs: Some(self.glyphs(view, line)) },
        }
    }

    /// A line's text from its first reading; None while OCR's answer is pending, unless `give_up`: then the font's
    /// reading as it is.
    fn text_of(&self, read: &LineRead, pad: usize, settle: bool, give_up: bool) -> Option<String> {
        let Some(glyphs) = &read.glyphs else { return Some(read.exact.clone().unwrap_or_default()) };
        let Some(ocr) = self.ocr(&padded(glyphs, pad)) else {
            return give_up.then(|| read.exact.clone().unwrap_or_default());
        };
        let text = match &read.exact {
            Some(exact) => fill_gaps(exact, &ocr),
            None => ocr,
        };
        // The bars are settled again once OCR's letters stand beside them ("?lNO" + "Y" is "YINO").
        Some(if settle { text::settle(&text) } else { text })
    }

    /// A line's glyphs, from the frame's own pixels (the game's small glyphs read better than an enlarged copy).
    fn glyphs(&self, view: &View<'_>, line: &Line) -> Mask {
        match line.source {
            Some((area, grey_only)) => lines::glyphs_at(view, area, grey_only),
            None => line.glyphs.clone(),
        }
    }

    /// A held entry's text, every read asked for (the browser reads them all at once); None while any is pending.
    fn read_held(&self, held: &Held, give_up: bool) -> Option<Reads> {
        let counter = |counter: &Option<LineRead>| match counter {
            Some(read) => self.counter_of(read, give_up).map(Some),
            None => Some(None),
        };
        match held {
            Held::Event(event) => Some(Reads::Event(event.clone())),
            Held::Chat(line) => self.chat_of(line, give_up).map(Reads::Chat),
            Held::Unseen { counter: read } => counter(read).map(Reads::Unseen),
            Held::Sales { rows, counter: read, ambiguous } => {
                let texts: Vec<Vec<Option<String>>> = rows
                    .iter()
                    .map(|lines| lines.iter().map(|line| self.text_of(line, OCR_PADS[0], true, give_up)).collect())
                    .collect();
                let value = counter(read);
                let texts: Option<Vec<Vec<String>>> = texts.into_iter().map(|row| row.into_iter().collect()).collect();
                Some(Reads::Sales { texts: texts?, value: value?, ambiguous: *ambiguous })
            }
        }
    }

    /// The events a held entry's text stands for, the counter's new value set.
    fn tell(&mut self, reads: Reads) -> Vec<ShopEvent> {
        match reads {
            Reads::Event(event) => vec![event],
            Reads::Chat(event) => event.into_iter().collect(),
            Reads::Unseen(value) => vec![ShopEvent::SaleUnseen { mesos: value.and_then(|v| self.commit_counter(v)) }],
            Reads::Sales { texts, value, ambiguous } => {
                let gain = value.and_then(|v| self.commit_counter(v));
                let sales = texts.iter().map(|lines| {
                    let text = |i: usize| lines.get(i).map_or("", String::as_str);
                    parse_sale(text(0), text(1), text(2))
                });
                let mut events = Vec::new();
                if ambiguous {
                    events.push(ShopEvent::AmbiguousSale);
                }
                events.extend(with_gain(sales.collect(), gain));
                events
            }
        }
    }

    /// The plate's letters are anti-aliased into its blue, so OCR gets their case wrong ("ShOpOwner" for "ShopOwner"). The
    /// chat log's lines are larger and cleaner, and the owner is in them ("ShopOwner has entered."): the spelling of the
    /// name there that is the plate's name (up to case and look-alikes) is the one to use.
    fn respell_owner_from_chat(&mut self, view: &View<'_>, chat: &[Line]) {
        let Some(owner) = self.owner.clone() else { return };
        if self.owner_spelled || self.owner_spelling_tries >= OWNER_SPELLING_TRIES {
            return;
        }
        let key = same_name_key(&owner);
        let mut pending = false;
        for line in chat.iter().take(OWNER_SPELLING_LINES) {
            let Some(text) = self.line_text(view, line, OCR_PADS[0]) else {
                pending = true;
                continue;
            };
            if let Some(ShopEvent::PlayerEntered(name) | ShopEvent::PlayerLeft(name)) = parse_chat(&text)
                && name != NO_NAME
                && same_name_key(&name) == key
            {
                self.owner = Some(name);
                self.owner_spelled = true;
                return;
            }
        }
        // A look counts once all its lines were read.
        if !pending {
            self.owner_spelling_tries += 1;
        }
    }

    /// A chat line's event (None: not one); the outer None while OCR's answer is pending.
    fn chat_of(&self, line: &LineRead, give_up: bool) -> Option<Option<ShopEvent>> {
        let mut event = None;
        for pad in OCR_PADS {
            event = parse_chat(&self.text_of(line, pad, true, give_up)?);
            let named = match &event {
                Some(ShopEvent::PlayerEntered(name) | ShopEvent::PlayerLeft(name)) => name != NO_NAME,
                _ => false,
            };
            // The font's whole reading is the same at every margin.
            if named || line.glyphs.is_none() {
                break;
            }
        }
        Some(event)
    }

    fn chat_events(&mut self, view: &View<'_>, obs: &Observation) -> Vec<Held> {
        let Some(chat) = obs.chat.as_ref().filter(|_| obs.chat_live) else { return Vec::new() };
        let set_up = self.set_up.take();
        let Some(known) = self.chat.replace(chat.clone()) else {
            // First sight of the page: history, unless we saw this store being set up. Then the page as it was (or,
            // covered then, its first line: the owner entering) is where the news starts: visitors in the seconds
            // before the open store was confirmed had been lost (live, two in the minute after opening).
            let Some(page) = set_up else { return Vec::new() };
            let start = if page.is_empty() { chat[..chat.len().min(1)].to_vec() } else { page };
            let added = new_at_back(&start, chat, lines::same).unwrap_or(0);
            return chat[chat.len() - added..].iter().map(|line| Held::Chat(self.line_read(view, line))).collect();
        };
        let Some(added) = new_at_back(&known, chat, lines::same) else {
            return vec![Held::Event(ShopEvent::LostSync(ListKind::Chat))];
        };
        chat[chat.len() - added..].iter().map(|line| Held::Chat(self.line_read(view, line))).collect()
    }
}

/// A held entry's text, all in.
enum Reads {
    Event(ShopEvent),
    Chat(Option<ShopEvent>),
    /// The counter's reading when it moved (inner None: not a number).
    Unseen(Option<Option<i64>>),
    Sales {
        texts: Vec<Vec<String>>,
        value: Option<Option<i64>>,
        ambiguous: bool,
    },
}

/// Where the character's name is in the status bar: under their job, right of the level box, offsets measured on a
/// real 1920x1200 capture from the bar's outline (reference pixels). The outline is found on the frame as captured, as
/// the hover thread finds it: resampled to reference pixels first, its 1 px line came out too light to count as the
/// outline (a 1366x768 client, a browser's capture of a Retina window scaled down), and the name was never read.
pub(super) fn hud_name_area(view: &View<'_>) -> Option<layout::Area> {
    let frame = view.frame;
    let strip = frame.height.min(scaled(crate::config::STATUS_BAR_STRIP_HEIGHT, view.scale).max(0) as usize);
    let top = frame.height - strip;
    let bar = find_bar(&frame.crop(0, top, frame.width, frame.height))?;
    let reference = |v: usize| (v as f32 / view.scale).round() as i32;
    let (x, y) = (reference(bar.x), reference(top + bar.top));
    Some((x + HUD_NAME.0, y + HUD_NAME.1, HUD_NAME.2, HUD_NAME.3))
}

/// The name most readings agree on (readings that differ only in case and look-alike letters are one name), when at
/// least `OWNER_VOTES` do and no other name has as many; spelled as `hint` spells it if that is the same name, else
/// as it was read most often (the first of those when level).
fn vote(reads: &[String], hint: Option<&String>) -> Option<String> {
    let mut names: Vec<(String, Vec<&String>)> = Vec::new();
    for read in reads {
        let key = same_name_key(read);
        match names.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1.push(read),
            None => names.push((key, vec![read])),
        }
    }
    let best = names.iter().map(|(_, reads)| reads.len()).max().unwrap_or(0);
    let leaders: Vec<&(String, Vec<&String>)> = names.iter().filter(|(_, reads)| reads.len() == best).collect();
    // A tie between two names is no answer yet: the next tries add readings.
    let [(key, reads)] = leaders.as_slice() else { return None };
    if best < OWNER_VOTES {
        return None;
    }
    if let Some(hint) = hint.filter(|h| same_name_key(h) == *key) {
        return Some(hint.clone());
    }
    let mut spellings: Vec<(&String, usize)> = Vec::new();
    for read in reads {
        match spellings.iter_mut().find(|(s, _)| s == read) {
            Some(entry) => entry.1 += 1,
            None => spellings.push((read, 1)),
        }
    }
    let most = spellings.iter().map(|&(_, n)| n).max().unwrap_or(0);
    spellings.iter().find(|&&(_, n)| n == most).map(|&(s, _)| s.clone())
}

/// What a list's part of a look found, for the log line.
fn describe_held(held: &[Held]) -> String {
    let mut parts = Vec::new();
    for entry in held {
        match entry {
            Held::Event(ShopEvent::LostSync(_)) => {
                parts.push("no longer lines up with the last page: lost".to_string());
            }
            Held::Event(event) => parts.push(event.describe()),
            Held::Sales { rows, counter, ambiguous } => {
                parts.push(format!("{} new rows", rows.len()));
                if counter.is_some() {
                    parts.push("counter moved".into());
                }
                if *ambiguous {
                    parts.push("one repeated row: how many sold is unknown".into());
                }
            }
            Held::Unseen { .. } => parts.push("closed, counter moved: a sale not seen".into()),
            Held::Chat(_) => {}
        }
    }
    let lines = held.iter().filter(|h| matches!(h, Held::Chat(_))).count();
    if lines > 0 {
        parts.push(format!("{lines} new lines"));
    }
    if parts.is_empty() { "no change".into() } else { parts.join(", ") }
}

/// When one sale is all there is, the counter's gain is its price; with several the gain is theirs together and goes to
/// none of them.
fn with_gain(mut sales: Vec<ShopEvent>, gain: Option<i64>) -> Vec<ShopEvent> {
    if let ([ShopEvent::Sale { mesos, .. }], Some(gain)) = (sales.as_mut_slice(), gain) {
        *mesos = Some(gain);
    }
    sales
}

#[cfg(test)]
mod name_tests {
    use super::*;
    use crate::market::sample::sample_items;

    #[test]
    fn sales_and_visitors_are_reported_with_settled_names() {
        let mut watcher = ShopWatcher::new(Box::new(|_| Some(String::new())));
        watcher.set_catalog(Arc::new(Catalog::new(sample_items(), None)));
        let sale = |item: &str, buyer: &str| ShopEvent::Sale {
            item: item.into(),
            buyer: buyer.into(),
            quantity: 2,
            mesos: None,
            item_id: None,
        };
        assert_eq!(
            watcher.settle_names(ShopEvent::PlayerEntered("AssassinSSR".into())),
            ShopEvent::PlayerEntered("AssassinSSR".into())
        );
        // A noisy item read becomes the catalog's name; a noisy buyer, the visitor's.
        assert_eq!(watcher.settle_names(sale("Emerald 0re", "As sass jnSSR")), sale("Emerald Ore", "AssassinSSR"));
        // Nothing like any item: kept as read.
        assert_eq!(watcher.settle_names(sale("Zzzzzzz Qqqq", "AssassinSSR")), sale("Zzzzzzz Qqqq", "AssassinSSR"));
    }
}
