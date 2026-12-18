//! Offline developer screenshots. No desktop integration or live input.
use super::*;

impl Desk {
    pub(super) fn preview_frame(
        &mut self,
        bar: bool,
        path: &std::path::Path,
    ) -> std::io::Result<()> {
        let mut frame = self
            .build_frame(bar)
            .ok_or_else(std::io::Error::last_os_error)?;
        frame.paint(self, 0., true);
        frame.png(path)
    }
    pub(super) fn preview(&mut self, dir: PathBuf) -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        self.sample_volume(None);
        running::demo(self);
        self.preview_frame(true, &dir.join("Taskbar.png"))?;
        self.enhanced_preview(&dir.join("Taskbar-enhanced.png"), Running(1))?;
        self.release_strip();
        self.card_preview(&dir.join("Left-AppBar.png"))?;
        self.preview_frame(true, &dir.join("Console-Running.png"))?;
        self.console = Default::default();
        self.preview_frame(true, &dir.join("console.png"))?;
        self.enhanced_preview(&dir.join("hover-enhanced.png"), Go(Folder(1)))?;
        if let Some((_, frame)) = self.island_surface() {
            frame.png(&dir.join("Island.png"))?;
            if let Some((_, line)) = self.island_line() {
                line.png(&dir.join("Island-Line.png"))?;
            }
            let original = self.data.settings.clone();
            for (width, height, top) in [(160, 26, 0), (160, 60, 12), (314, 40, 0)] {
                self.data.settings["island"]["compactWidth"] = width.into();
                self.data.settings["island"]["height"] = height.into();
                self.data.settings["island"]["top"] = top.into();
                if let Some((_, frame)) = self.island_surface() {
                    frame.png(&dir.join(format!("Island-{width}-{height}.png")))?;
                }
            }
            self.data.settings = original;
        }
        std::fs::write(dir.join("font.txt"), typography::selected(&self.data))?;
        self.hover_preview(&dir)?;
        let perf = self.perf;
        for n in [1, 25, 100] {
            self.perf = (n, if n == 100 { 100 } else { 65 });
            self.preview_frame(true, &dir.join(format!("Console-Perf-{n}.png")))?;
        }
        self.perf = perf;
        let mut tray_count = 0;
        for page in [Launcher, Center, Calendar, Settings, FontList, Tray]
            .into_iter()
            .chain((0..self.data.folders().len()).map(Folder))
        {
            self.select(page);
            if page == Tray {
                tray_count = self.apps.len();
            }
            self.preview_frame(false, &dir.join(format!("{page:?}.png")))?;
            if page == Launcher {
                self.preview_disk(&dir)?;
                self.select(Launcher);
            }
            if page == Center {
                self.preview_controls(&dir)?;
            }
            if page == Settings {
                for i in 1..settings::TABS.len() {
                    self.options.tab = i;
                    self.preview_frame(false, &dir.join(format!("Settings-{i}.png")))?;
                    if i == island::TAB {
                        self.options.hide_settings = true;
                        self.preview_frame(false, &dir.join("Island-Hide.png"))?;
                        self.options.hide_settings = false;
                    }
                }
                self.options.tab = 0;
            }
            if page == Launcher || page == Folder(0) {
                self.motion.popup = Item(0);
                self.preview_frame(false, &dir.join(format!("{page:?}-hover.png")))?;
            }
        }
        std::fs::write(
            dir.join("status.txt"),
            format!(
                "tray={} apps={} volume={} scale={}",
                tray_count,
                self.data.launcher().len(),
                self.volume,
                self.scale
            ),
        )
    }
}
