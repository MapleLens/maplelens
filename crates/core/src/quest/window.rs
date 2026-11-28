//! The game's Quest window, read from its OCR'd lines: which tab is open (In Progress, Available, Completed), the
//! quests listed, and the counts the selected quest shows ("Stumpy 0/1").
//!
//! **No capture of the window exists yet.** What is assumed here, to check on the first one: the three tabs are a row
//! of labels with those words; the window's text is the lines under that row, between its ends (with a margin); a
//! count is a line ending in "N/M". The open tab is told by its label's pixels (`selected_tab`), and a quest name is
//! a line the quest list knows, or one shaped like a title in the column of the known ones (kept by name).

use super::book::QuestBook;
use crate::geometry::Rect;
use crate::image::RgbImage;
use crate::market::catalog::key;
use crate::vision::map_tooltip::TextLine;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    InProgress,
    Available,
    Completed,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::InProgress, Tab::Available, Tab::Completed];

    pub fn label(self) -> &'static str {
        match self {
            Tab::InProgress => "In Progress",
            Tab::Available => "Available",
            Tab::Completed => "Completed",
        }
    }
}

/// How far around the tab row the window's text is taken, in tab-row heights (the list and the details pane are
/// wider than the tabs).
const SIDE_MARGIN_ROWS: i32 = 6;
/// A gap between two lines wider than this many line heights ends the window.
const MAX_GAP_ROWS: i32 = 6;
/// A quest title: a few words, none of them a count.
const TITLE_WORDS: std::ops::RangeInclusive<usize> = 1..=7;
/// Same column: left edges this close (pixels).
const COLUMN_SLACK: i32 = 8;
/// The open tab's label is drawn brighter: its mean luminance leads the others' by this much (of 255).
const SELECTED_LEAD: f32 = 12.0;

/// A count line: what (a monster or an item) and how many of how many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    pub what: String,
    pub have: u32,
    pub need: u32,
}

/// A quest the window lists: the quest list's id when it knows the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub id: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRead {
    /// The open tab, when its label's pixels say so.
    pub tab: Option<Tab>,
    pub quests: Vec<Listed>,
    pub counts: Vec<Count>,
    /// The window, as far as its text reaches (in the frame's pixels).
    pub rect: Rect,
    /// Each tab's label, for `selected_tab`.
    pub tabs: [Option<Rect>; 3],
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

fn rect_of(line: &TextLine) -> Rect {
    Rect::new(line.x, line.y, line.w, line.h)
}

/// The tab row: at least two of the three labels on one row. Returns each label's rectangle.
pub fn find_tabs(lines: &[TextLine]) -> Option<[Option<Rect>; 3]> {
    let found = |tab: Tab| lines.iter().filter(move |l| key(&l.text).contains(&key(tab.label())));
    for anchor in Tab::ALL.iter().flat_map(|&t| found(t)) {
        let row = |l: &&TextLine| (l.y + l.h / 2 - (anchor.y + anchor.h / 2)).abs() <= anchor.h.max(4);
        let near = |l: &&TextLine| (l.x - anchor.x).abs() <= anchor.h * 40;
        let tabs = Tab::ALL.map(|t| found(t).find(|l| row(l) && near(l)).map(rect_of));
        if tabs.iter().flatten().count() >= 2 {
            return Some(tabs);
        }
    }
    None
}

/// "Stumpy 0/1", "Blue Mushroom Cap 12 / 15": the last "N/M" of a line, and what comes before it.
pub fn parse_count(text: &str) -> Option<Count> {
    let text = text.trim();
    let slash = text.rfind('/')?;
    let need: String = text[slash + 1..].trim().chars().take_while(char::is_ascii_digit).collect();
    let before = text[..slash].trim_end();
    let digits_start = before.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |i| i + 1);
    let have = &before[digits_start..];
    let what = before[..digits_start].trim().trim_end_matches([':', '-', '(']).trim();
    let (have, need) = (have.parse().ok()?, need.parse().ok()?);
    let words = what.split_whitespace().count();
    (need > 0 && (1..=6).contains(&words)).then(|| Count { what: what.to_string(), have, need })
}

/// A line shaped like a quest title: a few words, starting with a capital or a bracket, no count, no sentence.
fn title_like(text: &str) -> bool {
    let text = text.trim();
    let first = text.chars().next().unwrap_or(' ');
    TITLE_WORDS.contains(&text.split_whitespace().count())
        && (first.is_ascii_uppercase() || first == '[')
        && !text.ends_with(['.', '!', '?', ','])
        && !text.contains('/')
        && text.chars().filter(char::is_ascii_alphabetic).count() >= 4
        && Tab::ALL.iter().all(|t| key(text) != key(t.label()))
}

/// The window's text under its tab row, read into quests and counts. None when there is no tab row.
pub fn read_window(lines: &[TextLine], book: &QuestBook) -> Option<WindowRead> {
    let tabs = find_tabs(lines)?;
    let row = tabs.iter().flatten().fold(None::<Rect>, |acc, r| Some(acc.map_or(*r, |a| union(a, *r))))?;
    let margin = row.h * SIDE_MARGIN_ROWS;
    let (left, right) = (row.x - margin, row.x + row.w + margin);
    let mut below: Vec<&TextLine> =
        lines.iter().filter(|l| l.y > row.y + row.h / 2 && l.x + l.w >= left && l.x <= right).collect();
    below.sort_by_key(|l| (l.y, l.x));
    let mut window = row;
    let mut bottom = row.y + row.h;
    let mut inside = Vec::new();
    for line in below {
        if line.y - bottom > row.h.max(line.h) * MAX_GAP_ROWS {
            break;
        }
        bottom = bottom.max(line.y + line.h);
        window = union(window, rect_of(line));
        inside.push(line);
    }
    let mut quests: Vec<Listed> = Vec::new();
    let mut counts = Vec::new();
    let mut columns: Vec<i32> = Vec::new();
    for line in &inside {
        if let Some(count) = parse_count(&line.text) {
            counts.push(count);
        } else if let Some(quest) = book.lookup(&line.text) {
            columns.push(line.x);
            if !quests.iter().any(|q| q.id == Some(quest.id)) {
                quests.push(Listed { name: quest.name.clone(), id: Some(quest.id) });
            }
        }
    }
    // Titles the quest list does not know, in the known titles' column: kept by name.
    for line in &inside {
        let in_column = columns.iter().any(|x| (line.x - x).abs() <= COLUMN_SLACK);
        if in_column
            && title_like(&line.text)
            && parse_count(&line.text).is_none()
            && book.lookup(&line.text).is_none()
            && !quests.iter().any(|q| key(&q.name) == key(&line.text))
        {
            quests.push(Listed { name: line.text.trim().to_string(), id: None });
        }
    }
    Some(WindowRead { tab: None, quests, counts, rect: window, tabs })
}

fn mean_luma(frame: &RgbImage, area: Rect) -> Option<f32> {
    let (x0, y0) = (area.x.max(0) as usize, area.y.max(0) as usize);
    let (x1, y1) =
        (((area.x + area.w).max(0) as usize).min(frame.width), ((area.y + area.h).max(0) as usize).min(frame.height));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut sum = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let [r, g, b] = frame.pixel(x, y);
            sum += (u64::from(r) * 299 + u64::from(g) * 587 + u64::from(b) * 114) / 1000;
        }
    }
    Some(sum as f32 / ((x1 - x0) * (y1 - y0)) as f32)
}

/// The open tab: the label drawn clearly brighter than the others (games light the open tab). None when no label
/// leads by `SELECTED_LEAD`.
pub fn selected_tab(frame: &RgbImage, tabs: &[Option<Rect>; 3]) -> Option<Tab> {
    let lumas: Vec<(Tab, f32)> =
        Tab::ALL.iter().zip(tabs).filter_map(|(&t, r)| Some((t, mean_luma(frame, (*r)?)?))).collect();
    let (best, luma) = lumas.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?;
    let runner_up = lumas.iter().filter(|(t, _)| *t != best).map(|(_, l)| *l).fold(f32::MIN, f32::max);
    (lumas.len() >= 2 && luma - runner_up >= SELECTED_LEAD).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::QuestName;

    fn book() -> QuestBook {
        let quests = [(10002, "Jane and the Mushroom"), (1021, "Roger's Apple"), (2000, "The Stumpy Problem")];
        QuestBook::new(quests.map(|(id, name)| QuestName { id, name: name.into(), level: None }))
    }

    fn at(text: &str, x: i32, y: i32) -> TextLine {
        TextLine::new(text, x, y, (text.len() * 6) as i32, 11)
    }

    /// The layout assumed: tabs on a row, the list under it, the selected quest's counts beside, a far-away line of
    /// the chat log that is not the window's.
    fn lines() -> Vec<TextLine> {
        vec![
            at("QUEST", 420, 180),
            at("In Progress", 400, 205),
            at("Available", 480, 205),
            at("Completed", 550, 205),
            at("Jane and the Mushroom", 405, 235),
            at("The Stumpy Problem", 405, 255),
            at("A Letter from Home", 405, 275),
            at("Bring the stumps to Mr. Goldstein.", 405, 320),
            at("Stumpy 0/1", 420, 340),
            at("Blue Mushroom Cap 12 / 15", 420, 355),
            at("Someone: selling stuff 1/2", 30, 900),
        ]
    }

    #[test]
    fn a_window_reads_its_quests_and_counts() {
        let read = read_window(&lines(), &book()).unwrap();
        let names: Vec<(&str, Option<u32>)> = read.quests.iter().map(|q| (q.name.as_str(), q.id)).collect();
        assert_eq!(
            names,
            [("Jane and the Mushroom", Some(10002)), ("The Stumpy Problem", Some(2000)), ("A Letter from Home", None)],
            "a title the data lacks is kept by name"
        );
        assert_eq!(
            read.counts,
            [
                Count { what: "Stumpy".into(), have: 0, need: 1 },
                Count { what: "Blue Mushroom Cap".into(), have: 12, need: 15 }
            ]
        );
        assert!(read.rect.y < 210 && read.rect.y + read.rect.h < 400, "the chat far below is not the window's");
        assert!(read.tabs.iter().all(Option::is_some));
    }

    #[test]
    fn no_tab_row_no_window() {
        let lines = [at("In Progress", 400, 205), at("Jane and the Mushroom", 405, 235)];
        assert!(read_window(&lines, &book()).is_none(), "one label alone could be anything");
    }

    #[test]
    fn counts() {
        assert_eq!(parse_count("Stumpy 0/1"), Some(Count { what: "Stumpy".into(), have: 0, need: 1 }));
        assert_eq!(parse_count("Horny Mushroom: 30/30").map(|c| c.what), Some("Horny Mushroom".into()));
        assert_eq!(parse_count("1/2"), None, "nothing counted");
        assert_eq!(parse_count("Stumpy 3/0"), None);
        assert_eq!(parse_count("Jane and the Mushroom"), None);
    }

    #[test]
    fn the_brightest_label_is_the_open_tab() {
        let mut frame = RgbImage::new(300, 40);
        let tabs =
            [Some(Rect::new(10, 10, 60, 12)), Some(Rect::new(100, 10, 60, 12)), Some(Rect::new(200, 10, 60, 12))];
        for (i, level) in [(0usize, 60u8), (1, 160), (2, 70)] {
            let r = tabs[i].unwrap();
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    frame.set_pixel(x as usize, y as usize, [level; 3]);
                }
            }
        }
        assert_eq!(selected_tab(&frame, &tabs), Some(Tab::Available));
        let even = RgbImage::new(300, 40);
        assert_eq!(selected_tab(&even, &tabs), None);
    }
}
