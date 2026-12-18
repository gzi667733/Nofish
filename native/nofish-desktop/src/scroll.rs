use super::*;

const TOP: i32 = 80;

#[derive(Default)]
pub(super) struct FolderScroll {
    pub offset: i32,
    max: i32,
    height: i32,
    row: i32,
    columns: usize,
    step: i32,
    remainder: i32,
    track_x: i32,
    pub grab: Option<i32>,
    pub glass: Vec<u8>,
    pub scrolling: bool,
}

impl FolderScroll {
    pub fn layout(
        &mut self,
        width: i32,
        count: usize,
        cols: i32,
        rows: i32,
        row: i32,
        files: bool,
    ) {
        self.row = row;
        self.columns = cols as usize;
        self.height = rows * row;
        self.track_x = width - 15;
        let total = count.div_ceil(self.columns).saturating_mul(row as usize);
        self.max = total
            .saturating_sub(self.height as usize)
            .min(i32::MAX as usize) as i32;
        self.offset = self.offset.min(self.max);
        self.step = (if files { 2 * row } else { row })
            .min(self.height / 2)
            .max(1);
        if self.max == 0 {
            self.grab = None;
            self.glass = Vec::new();
        }
    }
    pub fn first(&self) -> usize {
        (self.offset / self.row.max(1)) as usize * self.columns
    }
    pub fn set(&mut self, value: i32) -> bool {
        let next = value.clamp(0, self.max);
        std::mem::replace(&mut self.offset, next) != next
    }
    pub fn wheel(&mut self, delta: i16) -> bool {
        let amount = self.remainder - i32::from(delta) * self.step;
        self.remainder = amount % 120;
        self.set(self.offset.saturating_add(amount / 120))
    }
    pub fn page(&mut self, down: bool) -> bool {
        self.set(
            self.offset
                .saturating_add(if down { self.height } else { -self.height }),
        )
    }
    pub fn thumb(&self) -> Option<R> {
        if self.max == 0 || self.height <= 1 {
            return None;
        }
        let h = self.height as f64;
        let len = ((h * h / (h + self.max as f64)).round() as i32)
            .max(28)
            .min(self.height - 1);
        let y = (self.offset as f64 / self.max as f64 * (self.height - len) as f64).round() as i32;
        Some(r(self.track_x, TOP + y, 5, len))
    }
    pub fn press(&mut self, x: i32, y: i32) -> bool {
        let Some(b) = self.thumb() else { return false };
        if x < b.x - 6 || x >= b.x + b.w + 6 || !(TOP..TOP + self.height).contains(&y) {
            return false;
        }
        self.grab = Some(if (b.y..b.y + b.h).contains(&y) {
            y - b.y
        } else {
            b.h / 2
        });
        true
    }
    pub fn drag(&mut self, y: i32) -> bool {
        let (Some(b), Some(grab)) = (self.thumb(), self.grab) else {
            return false;
        };
        self.set(
            ((y - TOP - grab) as f64 * self.max as f64 / (self.height - b.h) as f64).round() as i32,
        )
    }
}

impl Desk {
    pub(super) fn scroll_redraw(&mut self) {
        self.motion.popup = Blank;
        self.scroll.scrolling = true;
        self.redraw();
        self.scroll.scrolling = false;
    }
}
