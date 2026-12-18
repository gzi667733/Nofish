use super::*;
impl Desk {
    fn control_tab(&mut self, tab: Tab) {
        let s = &mut self.controls;
        // Returning from a scan should never queue the home page behind it.
        if s.tab == Wifi && s.busy && !s.changing {
            s.worker = Worker::start(self.main);
        }
        s.tab = tab;
        s.snap = Snapshot::default();
        s.reset_input();
        s.notice = "";
        self.index = 0;
        s.request(None);
        self.redraw();
    }
    pub fn control_page(&mut self, forward: bool) {
        let s = &self.controls;
        if s.edit.is_some() {
            return;
        }
        let max = s.len().saturating_sub(1) / s.page_size();
        let next = self
            .index
            .saturating_add_signed(if forward { 1 } else { -1 })
            .min(max);
        if self.index != next {
            self.index = next;
            self.redraw();
        }
    }
    pub fn control_back(&mut self) {
        if self.controls.edit.is_some() {
            self.control(Cancel);
        } else if self.controls.tab != Home {
            self.control_tab(Home);
        } else {
            self.show(Closed);
        }
    }
    pub fn control_input(&mut self, w: usize) {
        let s = &mut self.controls;
        if s.edit.is_none() || s.changing {
            return;
        }
        if w == 13 {
            self.control(Connect);
            return;
        }
        if !self.cursor.edit(&mut s.password, w, usize::MAX, 64) {
            return;
        }
        self.redraw();
    }
    pub fn control(&mut self, op: Op) {
        let s = &mut self.controls;
        if (s.changing && !matches!(op, Open(_))) || ((s.edit.is_some() || s.busy) && op == Refresh)
        {
            return;
        }
        if s.tab == Wifi && s.busy && matches!(op, Pick(_)) {
            return;
        }
        s.notice = "";
        let job: Task = match op {
            Open(tab) => {
                self.control_tab(tab);
                return;
            }
            Refresh => {
                s.request(None);
                self.redraw();
                return;
            }
            Pair | SoundSettings | Location => {
                let target = match op {
                    Pair => system_exe("DevicePairingWizard.exe"),
                    Location => "ms-settings:privacy-location".into(),
                    _ => "ms-settings:sound".into(),
                };
                self.show(Closed);
                execute(self.main, &target, "", "");
                return;
            }
            Toggle(i) => {
                let Some(on) = s.snap.radios[i] else {
                    if s.busy {
                        return;
                    }
                    s.notice = "无线开关不可用，请检查系统设置";
                    self.redraw();
                    return;
                };
                match wireless::radio_job(i, !on) {
                    Ok(job) => {
                        Box::new(move || job().map_err(|_| "开关未生效，请检查无线设备权限"))
                    }
                    Err(_) => {
                        s.notice = "请允许应用控制无线设备";
                        self.redraw();
                        return;
                    }
                }
            }
            Pick(i) if s.tab == Wifi => {
                let Some(n) = s.snap.networks.get(i).cloned() else {
                    return;
                };
                if n.secure && !n.connected {
                    s.edit = Some(n);
                    s.password.clear();
                    self.redraw();
                    return;
                }
                Box::new(move || wifi_action(n, String::new()))
            }
            Connect => {
                let Some(n) = s.edit.clone() else { return };
                if s.password.is_empty() && !n.saved {
                    s.notice = "请先输入网络密码";
                    self.redraw();
                    return;
                }
                let password = std::mem::take(&mut s.password);
                Box::new(move || wifi_action(n, password))
            }
            Cancel => {
                s.reset_input();
                self.redraw();
                return;
            }
            Pick(i) => {
                let Some(d) = s.snap.devices.get(i).cloned() else {
                    return;
                };
                if s.tab == Outputs {
                    Box::new(move || {
                        sound::switch(&d.id).map_err(|_| "切换失败，可在声音设置中选择")
                    })
                } else if !d.id.is_empty() {
                    Box::new(move || {
                        sound::link(&d.id, !d.connected)
                            .map_err(|_| "设备不支持快速连接，请使用蓝牙设置")?;
                        for _ in 0..8 {
                            std::thread::sleep(std::time::Duration::from_millis(350));
                            if sound::outputs(true).is_ok_and(|out| {
                                out.iter()
                                    .any(|v| v.id == d.id && v.connected != d.connected)
                            }) {
                                return Ok(());
                            }
                        }
                        Err("连接状态未变化，请检查设备")
                    })
                } else {
                    self.click(Blue, 0);
                    return;
                }
            }
            AppMute(i) => {
                self.session_volume(i, None);
                return;
            }
            AppLevel(_) => return,
        };
        s.request(Some(job));
        self.redraw();
    }
    fn session_volume(&mut self, i: usize, value: Option<i32>) {
        let s = &mut self.controls;
        let Some(row) = s.snap.sessions.get(i) else {
            return;
        };
        if value == Some(row.volume) {
            return;
        }
        let id = row.id.clone();
        match sound::sessions(Some((&id, value, value.is_none()))) {
            Ok(rows) => {
                if let Some(item) = rows.into_iter().find(|item| item.id == id) {
                    s.snap.sessions[i] = item
                } else {
                    s.notice = "此音频会话已结束"
                }
            }
            Err(_) => s.notice = "无法调整应用音量",
        }
        self.redraw();
    }
    pub fn control_slide(&mut self, act: Action, x: i32) {
        let Some((b, _)) = self.hits.iter().find(|(_, a)| *a == act) else {
            return;
        };
        let value = slider_value(*b, x);
        match act {
            Volume if value != self.volume => self.volume_event(Some(value), false),
            Control(AppLevel(i)) => self.session_volume(i, Some(value)),
            _ => {}
        }
    }
}
fn wifi_action(n: WifiRow, password: String) -> Result<(), &'static str> {
    match wireless::wifi(&n, &password) {
        Ok(true) => Ok(()),
        _ if n.connected => Err("断开失败，请刷新后再试"),
        _ => Err("连接失败，请检查密码或网络状态"),
    }
}
