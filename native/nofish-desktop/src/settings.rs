//! Setting keys, range limits and transient editing state.
use super::*;
use serde_json::{Value, json};

pub const SIZE: (i32, i32) = (972, 676);
pub const ABOUT: usize = 6;
#[cfg(nofish_local_page)]
pub const LOCAL_PAGE: usize = ABOUT + 1;
pub const TABS: &[(&str, char)] = &[
    ("外观", '\u{e790}'),
    ("Console", '\u{e7f4}'),
    ("启动台", '\u{e80a}'),
    ("文件夹", '\u{e8b7}'),
    ("信息栏", '\u{e9d9}'),
    ("灵动岛", '\0'),
    ("关于", '\u{e946}'),
    #[cfg(nofish_local_page)]
    canvas::local_page::TAB,
];
const ACCENT: u32 = 0xff77b8ff;
const LOW: u32 = 0xffa6a6ad;
const SURFACE: u32 = 0xff1a1a1c;
const VARIANTS: [&str; 4] = ["Original", "Line", "Solid", "Accent"];
const STYLES: [&str; 4] = ["Computer", "Development", "Debugging", "Files"];
const STYLE_NAMES: [&str; 4] = ["电脑", "开发", "调试", "文件"];
const POS: [&str; 4] = ["BottomLeft", "BottomCenter", "BottomRight", "TopCenter"];
const COLORS: [&str; 3] = ["Blue", "Mint", "Lavender"];
const MATERIALS: [&str; 4] = [
    "AndroidLiquidGlass",
    "FrostedGlass",
    "PlainGlass",
    "PureBlack",
];
pub const TARGETS: [&str; 5] = ["dock", "launcher", "controlCenter", "island", "islandOpen"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Range {
    Opacity(usize),
    IslandWidth,
    CompactWidth,
    IdleSeconds,
    IslandHeight,
    IslandRound,
    EyeBrightness,
    IslandX,
    IslandY,
    Size,
    Gap,
    Corner,
    X,
    Y,
    Ratio,
    Cols,
    Rows,
    LauncherIcon,
    FolderIcon(usize),
}
use Range::*;
impl Range {
    fn spec(self) -> (i32, i32, &'static str) {
        match self {
            Opacity(_) | IslandRound => (0, 100, "%"),
            EyeBrightness => (10, 100, "%"),
            IslandWidth | CompactWidth => (160, 720, " px"),
            IdleSeconds => (1, 300, " 秒"),
            IslandHeight => (26, 60, " px"),
            IslandX => (-900, 900, " px"),
            IslandY => (0, 300, " px"),
            Size => (40, 200, "%"),
            Gap => (4, 36, " px"),
            Corner => (0, 80, " px"),
            X => (-600, 600, " px"),
            Y => (-300, 300, " px"),
            Ratio => (45, 100, "%"),
            Cols => (1, 12, ""),
            Rows => (1, 10, ""),
            LauncherIcon | FolderIcon(_) => (24, 96, " px"),
        }
    }
    fn key(self) -> (&'static str, &'static str, f64) {
        match self {
            EyeBrightness => ("island", "eyeBrightness", 1.),
            IslandWidth => ("island", "width", 466.),
            CompactWidth => ("island", "compactWidth", 320.),
            IdleSeconds => ("island", "idleSeconds", 30.),
            IslandHeight => ("island", "height", 40.),
            IslandRound => ("island", "roundness", 1.),
            IslandX => ("island", "offsetX", 0.),
            IslandY => ("island", "top", 0.),
            Size => ("dock", "sizeScale", 0.7),
            Gap => ("dock", "iconSpacing", 20.),
            Corner => ("appearance", "dockCornerRadius", 40.),
            X => ("dock", "offsetX", 0.),
            Y => ("dock", "offsetY", -20.),
            Ratio => ("launcher", "windowWorkAreaRatio", 0.66),
            Cols => ("launcher", "columns", 7.),
            Rows => ("launcher", "rows", 5.),
            LauncherIcon => ("launcher", "iconSize", 56.),
            _ => unreachable!(),
        }
    }
    fn get(self, v: &Value) -> i32 {
        let n = match self {
            Opacity(i) => wallpaper::params(v, i).1,
            FolderIcon(i) => number(&v["dock"]["folders"][i]["iconSize"], 48.),
            _ => {
                let (group, name, def) = self.key();
                number(&v[group][name], def)
            }
        };
        (n * if self.spec().2 == "%" { 100. } else { 1. }).round() as i32
    }
    pub(super) fn set(self, v: &mut Value, n: i32) {
        let (lo, hi, unit) = self.spec();
        let n = n.clamp(lo, hi);
        let value = if unit == "%" {
            json!(n as f64 / 100.)
        } else {
            json!(n)
        };
        match self {
            Opacity(i) => v["appearance"][format!("{}GlassTransparency", TARGETS[i])] = value,
            FolderIcon(i) => v["dock"]["folders"][i]["iconSize"] = value,
            _ => {
                let (g, k, _) = self.key();
                v[g][k] = value;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Tab(usize),
    Slide(Range),
    Step(Range, i32),
    Toggle(&'static str, &'static str),
    Material(usize, usize),
    Position(usize),
    Gradient(usize),
    Performance,
    SelectFolder(usize),
    Variant(usize),
    Move(i32),
    New(usize),
    Remove,
    EyeColor(u32),
    PickEye,
    EditCity,
    SaveCity,
    ClearCity,
    EditName,
    SaveName,
    CancelName,
    ResetPosition,
    ResetIsland,
    HideSettings,
    Privacy,
    WindowStyle(window_motion::Style),
    PreviewWindow,
    WakeKey,
}
use Op::*;
#[derive(Default)]
pub struct Options {
    pub tab: usize,
    pub hide_settings: bool,
    pub privacy: bool,
    // Screen pixels. Both the settings page and the font chooser use this center.
    pub center: Option<(i32, i32)>,
    pub grab: Option<(i32, i32)>,
    folder: usize,
    editing: Option<String>,
    drag: Option<(Range, i32)>,
    pub note: String,
    pub recording_key: bool,
}
impl Options {
    pub fn preview(&self, k: Range) -> Option<i32> {
        self.drag.filter(|d| d.0 == k).map(|d| d.1)
    }
    pub fn value(&self, v: &Value, k: Range) -> i32 {
        let (lo, hi, _) = k.spec();
        self.preview(k).unwrap_or_else(|| k.get(v)).clamp(lo, hi)
    }
    pub fn clear(&mut self) {
        self.hide_settings = false;
        self.privacy = false;
        self.grab = None;
        self.drag = None;
        self.editing = None;
        self.note.clear();
        self.recording_key = false;
    }
}

mod changes;
mod panel;
struct Ui<'a> {
    c: &'a mut Canvas,
    h: &'a mut Hits,
    data: &'a Data,
    opts: &'a Options,
}
pub const PALETTES: [(u32, u32); 3] = [
    (0xffd8edf4, 0xffdcdcf2),
    (0xffd5ede9, 0xffc8dbef),
    (0xffe7daf2, 0xffccd8ef),
];
fn index(values: &[&str], s: &str) -> usize {
    values.iter().position(|&v| v == s).unwrap_or(0)
}
pub fn palette(data: &Data) -> (u32, u32) {
    PALETTES[index(
        &COLORS,
        text(&data.settings["appearance"]["controlCenterCardGradient"]),
    )]
}

pub(super) fn enabled(settings: &Value, group: &str, key: &str) -> bool {
    let default = matches!(
        (group, key),
        ("appearance", "windowAnimation")
            | (
                "dock",
                "showStatusBar" | "showLauncherEntry" | "taskbarMode" | "openTaskManagerOnClick"
            )
            | (
                "island",
                "enabled"
                    | "followEyes"
                    | "hideFullscreen"
                    | "hideMaximized"
                    | "hideIdle"
                    | "keepWorking"
                    | "keepUnread"
            )
    );
    settings[group][key].as_bool().unwrap_or(default)
}
