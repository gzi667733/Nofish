use super::*;

pub(super) const BLINK: usize = 37;

// Character indices are shared by plain text and the masked password field.
#[derive(Default)]
pub(super) struct Cursor(pub Option<usize>);
impl Cursor {
    pub fn edit(
        &mut self,
        value: &mut String,
        key: usize,
        max_chars: usize,
        max_bytes: usize,
    ) -> bool {
        let count = value.chars().count();
        let pos = self.0.unwrap_or(count).min(count);
        let byte = |n| value.char_indices().nth(n).map_or(value.len(), |(i, _)| i);
        match key {
            8 if pos > 0 => {
                value.remove(byte(pos - 1));
                self.0 = Some(pos - 1);
            }
            127 if pos < count => {
                value.remove(byte(pos));
                self.0 = Some(pos);
            }
            _ => {
                let Some(ch) = char::from_u32(key as u32).filter(|c| !c.is_control()) else {
                    return false;
                };
                if count >= max_chars || value.len() + ch.len_utf8() > max_bytes {
                    return false;
                }
                value.insert(byte(pos), ch);
                self.0 = Some(pos + 1);
            }
        }
        true
    }
}
impl Desk {
    pub(super) fn blink_timer(&self, on: bool) {
        if self.pop.is_null() {
            return;
        }
        unsafe {
            KillTimer(self.pop, BLINK);
            if on {
                let period = GetCaretBlinkTime();
                if period != u32::MAX {
                    SetTimer(
                        self.pop,
                        BLINK,
                        if period == 0 { 500 } else { period },
                        None,
                    );
                }
            }
        }
    }
    pub(super) fn text_key(&mut self, key: u16) -> bool {
        let Some(input) = self.panel_frame.as_ref().and_then(|f| f.input.as_ref()) else {
            return false;
        };
        let count = input.stops.len() - 1;
        let pos = self.cursor.0.unwrap_or(count).min(count);
        self.cursor.0 = Some(match key {
            VK_LEFT => pos.saturating_sub(1),
            VK_RIGHT => (pos + 1).min(count),
            VK_HOME => 0,
            VK_END => count,
            VK_DELETE => {
                if pos < count {
                    match self.page {
                        Launcher | Quick => self.query_char(127),
                        Settings => {
                            self.pref_input(127);
                        }
                        Center => self.control_input(127),
                        _ => return false,
                    }
                }
                return true;
            }
            _ => return false,
        });
        self.redraw();
        true
    }
}

pub(super) struct Input {
    pub stops: Vec<i32>,
    pub rect: R,
    pub color: u32,
    pub visible: bool,
    pub under: Vec<u8>,
}
