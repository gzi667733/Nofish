use super::*;
impl Desk {
    pub fn drag_setting(&mut self, k: Range, x: i32, commit: bool) {
        let Some(&(b, _)) = self.hits.iter().find(|(_, a)| *a == Pref(Slide(k))) else {
            return;
        };
        let (lo, hi, _) = k.spec();
        let value = lo
            + (((x - b.x - 8) as f64 / (b.w - 16) as f64).clamp(0., 1.) * (hi - lo) as f64).round()
                as i32;
        if commit {
            self.options.drag = None;
            self.save_pref(|v| k.set(v, value));
        } else if self.options.drag != Some((k, value)) {
            self.options.drag = Some((k, value));
            if matches!(
                k,
                IslandWidth
                    | CompactWidth
                    | EyeBrightness
                    | IslandHeight
                    | IslandRound
                    | IslandX
                    | IslandY
                    | Opacity(island::LAYER)
                    | Opacity(island::EXPANDED)
            ) {
                self.redraw_island();
            }
            self.redraw();
        }
    }
    fn save_pref(&mut self, edit: impl FnOnce(&mut Value)) {
        match self.data.edit("settings.json", |v| {
            wallpaper::init_island(v);
            edit(v);
        }) {
            Ok(()) => {
                self.options.note = "已保存".into();
                self.reusable = false;
                self.redraw_bar();
                self.install_auto_hide();
                self.sync_taskbar();
            }
            Err(e) => self.options.note = e.to_string(),
        }
        self.island_preferences_changed();
        self.redraw();
    }
    pub(crate) fn record_wake_key(&mut self, vk: u16) {
        if vk == VK_ESCAPE {
            self.options.note.clear();
        } else if let Some(key) = game::capture(vk) {
            if key != 0 && !game::available(self.pop, key) {
                self.options.note = "快捷键已占用，请重选或按 Esc 取消".into();
                self.redraw();
                return;
            }
            self.options.recording_key = false;
            self.save_pref(|v| v["dock"]["gameRestoreKey"] = key.into());
            return;
        } else {
            return;
        }
        self.options.recording_key = false;
        self.redraw();
    }
    pub fn pref_input(&mut self, w: usize) -> bool {
        if self.page != Settings {
            return false;
        }
        let Some(s) = self.options.editing.as_mut() else {
            return false;
        };
        if w == 13 {
            self.pref(if self.options.tab == island::TAB {
                SaveCity
            } else {
                SaveName
            });
            return true;
        }
        if !self.cursor.edit(s, w, 28, usize::MAX) {
            return true;
        }
        self.redraw();
        true
    }
    pub fn pref(&mut self, op: Op) {
        if self.page != Settings {
            return;
        }
        let len = self.data.folders().len();
        let i = self.options.folder.min(len.saturating_sub(1));
        let mut name = String::new();
        self.options.note.clear();
        let recording = std::mem::take(&mut self.options.recording_key);
        match op {
            WakeKey => {
                self.options.recording_key = !recording;
                if !recording {
                    self.options.note="Ctrl、Alt、Shift 中任选两个或三个，加字母、数字或 F1–F11。Delete 清除，Esc 取消".into();
                }
                self.redraw();
                return;
            }
            Toggle("launcher", "useLauncherForWindowsKey") if self.isolated => return,
            PreviewWindow => {
                self.preview_window_animation();
                return;
            }
            Update(action) => return self.update_action(action),
            Privacy => {
                let show = !self.options.privacy;
                self.options.clear();
                self.options.tab = ABOUT;
                self.options.privacy = show;
                self.redraw();
                return;
            }
            HideSettings => {
                let show = !self.options.hide_settings;
                self.options.clear();
                self.options.hide_settings = show;
                self.redraw();
                return;
            }
            Tab(n) => {
                self.options.clear();
                self.options.tab = n;
                self.redraw();
                return;
            }
            SelectFolder(n) => {
                self.options.clear();
                self.options.folder = n;
                self.redraw();
                return;
            }
            PickEye => {
                use windows_sys::Win32::UI::Controls::Dialogs::*;
                let bgr = |rgb: u32| (rgb & 0xff00) | ((rgb & 0xff) << 16) | ((rgb >> 16) & 0xff);
                let mut custom = [0xffffff; 16];
                let mut choose = CHOOSECOLORW {
                    lStructSize: size_of::<CHOOSECOLORW>() as _,
                    hwndOwner: self.pop,
                    rgbResult: bgr(island::eye_rgb(&self.data)),
                    lpCustColors: custom.as_mut_ptr(),
                    Flags: CC_FULLOPEN | CC_RGBINIT,
                    ..Default::default()
                };
                if unsafe { ChooseColorW(&mut choose) } != 0 {
                    self.pref(EyeColor(bgr(choose.rgbResult)));
                }
                return;
            }
            EditCity => {
                self.options.editing.get_or_insert_with(String::new);
                self.options.note =
                    "本地匹配城市名或拼音，将城市中心坐标发送至 MET Norway 查询预报。".into();
                self.redraw();
                return;
            }
            SaveCity | ClearCity => {
                let city = if op == ClearCity {
                    String::new()
                } else {
                    let city = self.options.editing.as_deref().unwrap_or("").trim();
                    if city.chars().count() < 2
                        || !city
                            .chars()
                            .all(|v| v.is_alphabetic() || " ·-\'".contains(v))
                    {
                        self.options.note = "请输入有效的城市名，例如杭州。".into();
                        self.redraw();
                        return;
                    }
                    city.to_owned()
                };
                self.options.editing = None;
                self.save_pref(|v| v["island"]["weatherCity"] = city.into());
                self.city_changed();
                return;
            }
            EditName | SaveName | Remove | Variant(_) if len == 0 => return,
            EditName => {
                self.options.editing = Some(text(&self.data.folders()[i]["name"]).into());
                self.redraw();
                return;
            }
            CancelName => {
                self.options.editing = None;
                self.redraw();
                return;
            }
            SaveName => {
                name = self
                    .options
                    .editing
                    .take()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                if name.is_empty() {
                    self.options.note = "文件夹名称不能为空".into();
                    self.redraw();
                    return;
                }
            }
            Remove => {
                let prompt = format!(
                    "从 Console 移除「{}」及其入口？磁盘上的文件和应用会保留。",
                    text(&self.data.folders()[i]["name"])
                );
                if unsafe {
                    MessageBoxW(
                        self.pop,
                        wide(prompt).as_ptr(),
                        wide("移除文件夹").as_ptr(),
                        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                    )
                } != IDYES
                {
                    return;
                }
                self.options.folder = i.saturating_sub(1);
            }
            New(_) => self.options.folder = len,
            Move(by) => {
                let to = i.saturating_add_signed(by as isize);
                if to == i || to >= len {
                    return;
                }
                self.options.folder = to;
            }
            _ => {}
        }
        if matches!(
            op,
            New(_)
                | Variant(_)
                | Move(_)
                | Remove
                | Toggle("appearance", "launchpadIconFilled")
                | Toggle("dock", "showLauncherEntry")
        ) {
            self.images = Images::default();
            self.options.editing = None;
        }
        self.save_pref(|v| {
            if let Some(appearance) = v["appearance"].as_object_mut() {
                appearance.remove("trayAnimation");
            }
            apply(v, op, i, name)
        });
        if op == Toggle("launcher", "useLauncherForWindowsKey") {
            self.bind_key();
        }
    }
}
fn apply(v: &mut Value, op: Op, i: usize, name: String) {
    match op {
        Toggle(group, key) => v[group][key] = json!(!enabled(v, group, key)),
        WindowStyle(style) => v["appearance"]["windowAnimationStyle"] = json!(style.key()),
        EyeColor(rgb) => v["island"]["eyeColor"] = json!(rgb),
        Material(i, j) => {
            v["appearance"][format!("{}GlassMaterial", TARGETS[i])] = json!(MATERIALS[j])
        }
        Position(j) => v["dock"]["placement"] = json!(POS[j]),
        ResetIsland => {
            for k in [
                CompactWidth,
                IslandWidth,
                IslandHeight,
                IslandRound,
                IslandX,
                IslandY,
            ] {
                let (group, key, default) = k.key();
                v[group][key] = json!(default);
            }
        }
        ResetPosition => {
            v["dock"]["offsetX"] = json!(0);
            v["dock"]["offsetY"] = json!(0);
        }
        Gradient(j) => v["appearance"]["controlCenterCardGradient"] = json!(COLORS[j]),
        Performance => {
            let a = &mut v["dock"]["statusBarSecondaryItems"];
            let mut items = list(a).to_vec();
            if items.iter().any(|s| s == "performance") {
                items.retain(|s| s != "performance")
            } else {
                items.push(json!("performance"))
            }
            *a = Value::Array(items);
        }
        Step(k, by) => k.set(v, k.get(v) + by),
        New(j) => {
            let folders = &mut v["dock"]["folders"];
            if !folders.is_array() {
                *folders = json!([]);
            }
            let id = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            folders.as_array_mut().unwrap().push(json!({
                "id": format!("{id:032x}"),
                "name": STYLE_NAMES[j],
                "style": STYLES[j],
                "iconVariant": "Original",
                "items": [],
                "directories": [],
                "iconSize": 48
            }));
            seed_computer(folders.as_array_mut().unwrap().last_mut().unwrap());
        }
        Remove => {
            v["dock"]["folders"].as_array_mut().unwrap().remove(i);
        }
        Move(by) => v["dock"]["folders"]
            .as_array_mut()
            .unwrap()
            .swap(i, i.saturating_add_signed(by as isize)),
        SaveName => v["dock"]["folders"][i]["name"] = json!(name),
        Variant(j) => v["dock"]["folders"][i]["iconVariant"] = json!(VARIANTS[j]),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switches_display_the_value_that_the_next_click_inverts() {
        for (group, key, default) in [
            ("dock", "taskbarMode", true),
            ("dock", "openTaskManagerOnClick", true),
            ("dock", "leftAppBar", false),
            ("island", "keepUnread", true),
            ("launcher", "useLauncherForWindowsKey", false),
            ("appearance", "windowAnimation", true),
        ] {
            let mut settings = json!({});
            assert_eq!(enabled(&settings, group, key), default);
            for expected in [!default, default] {
                apply(&mut settings, Toggle(group, key), 0, String::new());
                assert_eq!(enabled(&settings, group, key), expected);
                assert_eq!(settings[group][key], expected);
            }
        }
    }
}
