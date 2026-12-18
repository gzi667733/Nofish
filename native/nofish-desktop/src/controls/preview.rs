use super::*;
impl Desk {
    pub fn preview_controls(&mut self, dir: &std::path::Path) -> std::io::Result<()> {
        let state = &mut self.controls;
        state.snap.radios = [Some(true), Some(true)];
        state.snap.device = "扬声器 (Realtek(R) Audio)".into();
        for (n, name) in [
            "Studio",
            "Guest",
            "Home Wi-Fi",
            "Library",
            "Office 5G",
            "Garden",
        ]
        .into_iter()
        .enumerate()
        {
            let mut row = WifiRow::default();
            row.name = name.into();
            row.bars = 5 - n as u8;
            row.connected = n == 0;
            row.secure = n != 1;
            row.saved = n == 0;
            state.snap.networks.push(row);
        }
        state.snap.sessions = ["音乐", "浏览器", "系统声音"]
            .into_iter()
            .enumerate()
            .map(|(i, name)| Session {
                name: name.into(),
                volume: 78 - i as i32 * 25,
                mute: i == 2,
                ..Default::default()
            })
            .collect();
        state.snap.devices = vec![
            Output {
                name: "蓝牙耳机".into(),
                id: "audio".into(),
                connected: true,
                selected: true,
            },
            Output {
                name: "无线键盘".into(),
                connected: true,
                ..Default::default()
            },
        ];
        for tab in [Home, Wifi, Bluetooth, Mixer, Outputs] {
            self.controls.tab = tab;
            if tab == Outputs {
                self.controls.snap.devices[1].name = "扬声器 (Realtek(R) Audio)".into();
            }
            self.preview_frame(false, &dir.join(format!("Center-{tab:?}.png")))?;
        }
        self.controls.tab = Wifi;
        self.controls.edit = Some(self.controls.snap.networks[2].clone());
        self.preview_frame(false, &dir.join("Center-Password.png"))?;
        Ok(())
    }
}
