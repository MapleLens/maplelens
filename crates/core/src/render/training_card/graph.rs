//! The strip's graph, behind its numbers: EXP a minute over the last ten minutes, a thin gold line over a glow fading
//! down (like meso.watch's price trends). Each point is the minute before it, so kills read as a pace and not a comb;
//! the time axis is fixed, so a young session fills only the right of it; the session's average is a dashed line to
//! read the pace against; level ups are marked where they happened, and the newest point glows.

use crate::render::canvas::Canvas;
use crate::render::theme::{self, Rgba};
use crate::training::session::{ExpGraph, GRAPH_S, GRAPH_STEP_S};

/// Fewer points than this is no trend yet.
const MIN_POINTS: usize = 3;
/// Headroom over the highest point, so the line never runs along the top.
const HEADROOM: f64 = 1.2;
const LINE: Rgba = theme::with_alpha(theme::GOLD, 150);
const GLOW_TOP: Rgba = theme::with_alpha(theme::GOLD, 64);
const GLOW_BOTTOM: Rgba = theme::with_alpha(theme::GOLD, 0);
const AVERAGE: Rgba = theme::with_alpha(theme::TEXT_FAINT, 110);
const LEVEL_UP: Rgba = theme::with_alpha(theme::BULLET, 110);
const DASH: f32 = 3.0;

pub(super) fn draw(cv: &mut Canvas<'_>, area: (f32, f32, f32, f32), graph: &ExpGraph, average: Option<f64>) {
    let last = graph.rates.len().saturating_sub(1);
    let points: Vec<(f32, f64)> = (graph.rates.iter().enumerate())
        .map(|(i, &rate)| (1.0 - ((last - i) as f64 * GRAPH_STEP_S / GRAPH_S) as f32, rate))
        .collect();
    let level_ups: Vec<f32> = graph.level_ups.iter().map(|&age| 1.0 - (age / GRAPH_S) as f32).collect();
    plot(cv, area, &points, &level_ups, average);
}

/// The line through `points` (where along the width, 0-1, and the rate), its glow, the average dashed, level ups
/// marked (where along the width), in `(x, y, w, h)`: the strip's graph and the session report's.
pub fn plot(
    cv: &mut Canvas<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    points: &[(f32, f64)],
    level_ups: &[f32],
    average: Option<f64>,
) {
    let top = points.iter().map(|(_, r)| *r).chain(average).fold(0.0, f64::max) * HEADROOM;
    if points.len() < MIN_POINTS || top <= 0.0 {
        return;
    }
    let level = |rate: f64| y + h - h * (rate / top) as f32;
    let line: Vec<(f32, f32)> = points.iter().map(|&(at, rate)| (x + w * at, level(rate))).collect();
    let (first, newest) = (line[0], line[line.len() - 1]);
    let mut glow = line.clone();
    glow.extend([(newest.0, y + h), (first.0, y + h)]);
    cv.gradient_polygon(&glow, (y, y + h), &[(0.0, GLOW_TOP), (1.0, GLOW_BOTTOM)]);
    if let Some(ay) = average.filter(|a| *a > 0.0).map(level) {
        let mut dx = first.0;
        while dx < x + w {
            cv.rect(dx, ay, DASH.min(x + w - dx), 0.75, AVERAGE);
            dx += 2.0 * DASH;
        }
    }
    for lx in level_ups.iter().map(|&at| x + w * at).filter(|&lx| lx >= first.0) {
        cv.rect(lx - 0.5, y, 1.0, h, LEVEL_UP);
        cv.polygon(&[(lx - 3.0, y), (lx + 3.0, y), (lx, y + 4.0)], theme::BULLET);
    }
    cv.polyline(&line, LINE, 1.25);
    cv.circle(newest.0 - 1.0, newest.1, 3.5, theme::with_alpha(theme::GOLD, 60), None);
    cv.circle(newest.0 - 1.0, newest.1, 1.75, theme::GOLD, None);
}
