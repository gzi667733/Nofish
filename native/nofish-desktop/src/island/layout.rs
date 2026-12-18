use super::*;
pub(super) fn place(work: R, bar: R, scale: f64, width: i32, height: i32, x: i32, top: i32) -> R {
    let px = |n: i32| (n as f64 * scale).round() as i32;
    let w = px(width).clamp(1, work.w.max(1));
    let h = px(height).clamp(1, work.h.max(1));
    let centered = work.x + (work.w - w) / 2;
    let wanted = work.fit((centered + px(x)) as i64, (work.y + px(top)) as i64, w, h);
    // A Console pinned at the top gets the first row.
    if bar.w > 0
        && (wanted.x as i64) < bar.right()
        && (bar.x as i64) < wanted.right()
        && (wanted.y as i64) < bar.bottom() + i64::from(px(6))
        && (bar.y as i64) < wanted.bottom() + i64::from(px(6))
    {
        let below = bar.bottom() + i64::from(px(8));
        let y = if below + i64::from(h) <= work.bottom() {
            below
        } else {
            i64::from(bar.y - px(8) - h)
        };
        return work.fit(wanted.x.into(), y, w, h);
    }
    wanted
}

pub(super) fn header_target(w: i32, x: i32, preview: bool) -> Option<Slot> {
    slots(w, preview)
        .into_iter()
        .find(|&(_, left, n)| (left..left + n).contains(&x))
        .map(|(slot, _, _)| if slot == Preview { Alerts } else { slot })
}
pub(super) fn slots(w: i32, preview: bool) -> Vec<(Slot, i32, i32)> {
    // Keep the bell and preview adjacent. Drop optional shortcuts before
    // shrinking the text below a readable size on a narrow island.
    let mut items = vec![
        (Eyes, 34),
        (Alerts, 28),
        (Preview, 0),
        (Time, 54),
        (Weather, 61),
        (Codex, 32),
        (Gear, 32),
    ];
    if !preview {
        items.retain(|a| a.0 != Preview);
    }
    let thresholds = if preview {
        [(342, Time), (286, Eyes), (236, Gear)]
    } else {
        [(286, Time), (235, Eyes), (200, Gear)]
    };
    for (min, slot) in thresholds {
        if w < min {
            items.retain(|a| a.0 != slot);
        }
    }
    if w < 205 {
        for (slot, n) in &mut items {
            if *slot == Weather {
                *n = 28;
            }
        }
    }
    let pad = if w < 236 {
        7
    } else if w < 375 {
        12
    } else {
        18
    };
    // Leave room for the eyes to track right without moving the clock or shortcuts.
    let eye_gap = if items.first().is_some_and(|item| item.0 == Eyes) {
        14
    } else {
        0
    };
    let spare = w - 2 * pad - eye_gap - items.iter().map(|s| s.1).sum::<i32>();
    // Without a summary, distribute the spare width evenly across shortcuts.
    let gaps = items.len() as i32 - 1;
    let mut x = pad;
    items
        .into_iter()
        .enumerate()
        .map(|(index, (slot, size))| {
            let width = if slot == Preview { spare } else { size };
            let extra = if preview {
                0
            } else {
                index as i32 * spare / gaps
            };
            let a = (slot, x + extra, width);
            x += width;
            if slot == Eyes {
                x += eye_gap;
            }
            a
        })
        .collect()
}
impl Desk {
    // Ignore transient notification panels, auto-hide and hover animations.
    pub(crate) fn island_header(&self) -> Option<R> {
        self.island_enabled()
            .then(|| self.island_size(self.isle.show_summary(), false).0)
    }
    pub(super) fn island_geometry(&self) -> (R, f64, i32) {
        self.island_size(self.isle.show_summary(), self.isle.page.is_some())
    }
    pub(super) fn island_size(&self, summary: bool, expanded: bool) -> (R, f64, i32) {
        let value = |k| self.options.value(&self.data.settings, k);
        let h = value(IslandHeight);
        let w = if expanded {
            value(IslandWidth).max(438)
        } else if summary {
            value(IslandWidth)
        } else {
            value(CompactWidth)
        };
        let full = if expanded {
            h + self.isle.footer() + if self.isle.reveal.is_some() { 10 } else { 37 }
        } else {
            h
        };
        let scale = self
            .scale
            .min(self.work.w as f64 / w as f64)
            .min(self.work.h as f64 / full as f64);
        (
            place(
                self.work,
                self.bar,
                scale,
                w,
                full,
                value(IslandX),
                value(IslandY),
            ),
            scale,
            h,
        )
    }
}
