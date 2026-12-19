use super::*;
use serde_json::json;
impl Desk {
    pub(super) fn folder(&self) -> Option<usize> {
        if let Folder(n) = self.page {
            Some(n)
        } else {
            None
        }
    }
    pub(crate) fn add(&mut self, b: bool, paths: Vec<String>, target: Action) {
        let folder = if let Go(Folder(i)) = target {
            Some(i)
        } else if b {
            None
        } else {
            self.folder()
        };
        let pin = folder.is_none() && b && !matches!(target, Go(Launcher));
        let dirs = folder.is_some_and(|i| self.data.folders()[i]["style"] == "Files");
        if dirs && paths.iter().any(|p| !std::path::Path::new(p).is_dir()) {
            message(self.pop, "请拖入文件夹以映射目录。");
            return;
        }
        self.reusable = false;
        check(self.pop, self.data.add(folder, &paths, pin));
        self.refresh();
        self.redraw();
        self.redraw_bar();
    }
    pub(super) fn item(&self, act: Action) -> Option<App> {
        match act {
            Pin(i) => self.data.pinned().get(i).cloned(),
            Item(i) => self.items.get(i).cloned(),
            _ => None,
        }
    }
    fn open(&mut self, a: App, admin: bool) {
        self.show(Closed);
        if admin {
            admin::application(self.main, a);
        } else {
            launch::open(self.main, a);
        }
    }
    pub(crate) fn invoke_tray(&mut self, i: usize, right: bool) {
        let Some(app) = self.apps.get(i) else {
            self.stop_tray_load();
            return;
        };
        if app.own(self.main) {
            self.stop_tray_load();
            if right {
                self.tray_menu = true;
                self.context(Blank, self.pop);
            } else {
                self.show(Settings);
            }
            return;
        }
        self.tray_menu = right;
        self.tray_action(i, right);
    }
    pub(super) fn context(&mut self, act: Action, h: HWND) {
        if let Running(index) | MoreRunning(index) = act {
            self.running_context(index, matches!(act, MoreRunning(_)));
            return;
        }
        if act == FullSearch {
            self.remove_search();
            return;
        }
        if let TrayApp(i) = act {
            self.stop_tray_load();
            self.invoke_tray(i, true);
            return;
        }
        if let Some(app) = self.item(act) {
            let pin = matches!(act, Pin(_));
            let remove = pin
                || self.folder().is_some() && self.path.is_empty()
                || self.page == Launcher
                    && self
                        .data
                        .launcher()
                        .iter()
                        .any(|a| !app.id.is_empty() && a.id == app.id);
            let mut options = vec![
                "打开",
                "以管理员身份运行",
                "选择打开方式…",
                "打开所在目录",
                "查看路径",
            ];
            if remove {
                options.push(if pin {
                    "取消固定"
                } else if self.dirs() {
                    "移除映射（保留文件）"
                } else {
                    "移除入口"
                });
            } else {
                options.push("添加到启动台");
            }
            if self.dirs() && !self.path.is_empty() && matches!(act, Item(_)) {
                options.push("删除到回收站…");
            }
            match menu(typography::selected(&self.data), h, &options) {
                7 => {
                    if let Item(i) = act {
                        self.recycle_file(i);
                    }
                }
                1 => self.open(app, false),
                2 => self.open(app, true),
                3 => {
                    if let Some(exe) = pick(h, true) {
                        self.show(Closed);
                        execute(self.main, &exe, &format!("\"{}\"", app.target), "");
                    }
                }
                4 => {
                    self.show(Closed);
                    execute(
                        self.main,
                        &launch::explorer().to_string_lossy(),
                        &format!("/select,\"{}\"", app.target),
                        "",
                    );
                }
                5 => message(h, &app.target),
                6 => {
                    if remove {
                        check(h, self.data.rearrange(self.folder(), &app, None, pin));
                    } else {
                        check(h, self.data.add(None, &[app.target], false));
                    }
                    self.refresh();
                    self.redraw();
                    self.redraw_bar();
                }
                _ => {}
            }
            return;
        }
        let list = ["启动台", "设置", "重新加载配置", "退出 Nofish"];
        match menu(typography::selected(&self.data), h, &list) {
            1 => self.show(Launcher),
            2 => self.show(Settings),
            3 => match Data::load(self.data.root.clone()) {
                Ok(d) => {
                    self.show(Closed);
                    self.reusable = false;
                    self.data = d;
                    self.search = Default::default();
                    self.images = Images::default();
                    self.install_auto_hide();
                    self.bind_key();
                    self.redraw_bar();
                }
                Err(e) => message(h, &e.to_string()),
            },
            4 => self.quit(),
            _ => {}
        }
    }
    fn quit(&self) {
        unsafe {
            PostMessageW(self.main, EXIT, 0, 0);
        }
    }
    fn power(&self) {
        unsafe {
            let action = menu(
                typography::selected(&self.data),
                self.pop,
                &["关机", "重新启动"],
            );
            if !(1..=2).contains(&action) {
                return;
            }
            let msg = if action == 1 {
                "确认关闭计算机？"
            } else {
                "确认重新启动计算机？"
            };
            if MessageBoxW(
                self.pop,
                wide(msg).as_ptr(),
                wide("Nofish").as_ptr(),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
            ) == IDYES
            {
                execute(
                    self.pop,
                    &system_exe("shutdown.exe"),
                    if action == 1 { "/s /t 0" } else { "/r /t 0" },
                    "",
                );
            }
        }
    }
    pub(crate) fn click(&mut self, act: Action, x: i32) {
        match act {
            Running(index) | MoreRunning(index) => {
                // Closing an open panel can change the foreground window.
                let foreground = unsafe { GetForegroundWindow() };
                self.show(Closed);
                self.activate_running(index, matches!(act, MoreRunning(_)), foreground);
                self.probe_fullscreen();
            }
            Control(op) => self.control(op),
            Prev | Next if self.page == Center => self.control_page(act == Next),
            Blank
                if matches!(
                    self.page,
                    Launcher | Folder(_) | Settings | FontList | Center | Quick
                ) => {}
            Blank => self.show(Closed),
            PickApp(op) => self.pick_app(op),
            Clear if self.page == Quick => {
                self.query.clear();
                self.cursor.0 = None;
                self.filter_quick()
            }
            Prev | Next if self.page == Quick => self.quick_page(act == Next),
            Pref(op) => self.pref(op),
            Go(p) => self.show(if self.page == p { Closed } else { p }),
            Item(_) | Pin(_) => {
                if let Some(a) = self.item(act) {
                    if matches!(act, Item(_)) && self.dirs() && a.directory {
                        self.path.push(a.target.into());
                        self.scroll = Default::default();
                        self.index = 0;
                        self.refresh();
                        self.redraw();
                    } else {
                        self.open(a, false);
                    }
                }
            }
            TrayApp(i) => self.invoke_tray(i, false),
            ShowUpdates => {
                self.options.tab = settings::ABOUT;
                self.show(Settings);
            }
            RetryTray => {
                self.reload_tray();
                self.redraw();
            }
            Power => self.power(),
            Back => {
                self.path.pop();
                self.scroll = Default::default();
                self.index = 0;
                self.refresh();
                self.redraw();
            }
            Prev | Next if matches!(self.page, Folder(_)) => {
                if self.scroll.page(act == Next) {
                    self.scroll_redraw();
                }
            }
            Prev | Next => {
                let len = if self.page == Tray {
                    self.apps.len()
                } else {
                    self.items.len()
                };
                if self.page == Calendar {
                    self.month = (self.month + if act == Prev { -1 } else { 1 }).clamp(-1200, 1200);
                } else if act == Next && self.index + 1 < len.div_ceil(self.cap) {
                    self.index += 1;
                } else if act == Prev && self.index > 0 {
                    self.index -= 1;
                } else {
                    return;
                }
                self.redraw();
            }
            Terminal => {
                self.show(Closed);
                admin::terminal(self.main);
            }
            Event | Network | Blue | Perf => {
                let target = match act {
                    Event => system_exe("eventvwr.msc"),
                    Perf => system_exe("Taskmgr.exe"),
                    Blue => "ms-settings:bluetooth".into(),
                    Network => "ms-settings:network-wifi".into(),
                    _ => unreachable!(),
                };
                self.show(Closed);
                execute(self.main, &target, "", "");
            }
            Volume => self.control_slide(Volume, x),
            Mute => self.volume_event(None, true),
            GameMode => self.enter_game(),
            Add => {
                let path = if self.dirs() {
                    choose_dir(self.pop)
                } else {
                    pick(self.pop, false)
                };
                if let Some(s) = path {
                    self.add(self.page == Settings, vec![s], Blank);
                }
            }
            FullSearch => self.toggle_search(),
            Search => {
                self.cursor.0 = self
                    .panel_frame
                    .as_ref()
                    .and_then(|f| f.input.as_ref())
                    .and_then(|field| {
                        field
                            .stops
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, stop)| stop.abs_diff(x))
                            .map(|(i, _)| i)
                    });
                self.redraw();
            }
            Clear => {
                self.cursor.0 = None;
                self.query.clear();
                self.index = 0;
                self.refresh();
                self.redraw();
            }
            ChooseFont(i) => {
                if let Some(&(name, _)) = typography::CHOICES.get(i)
                    && typography::available(name)
                {
                    check(
                        self.pop,
                        self.data.edit("settings.json", |v| {
                            v["appearance"]["interfaceFont"] = json!(name)
                        }),
                    );
                    self.reusable = false;
                    self.redraw_bar();
                    self.redraw_island();
                    self.redraw();
                }
            }
            Resize(delta) => {
                let i = self.folder();
                check(
                    self.pop,
                    self.data.edit("settings.json", |v| {
                        let f = if let Some(n) = i {
                            &mut v["dock"]["folders"][n]
                        } else {
                            &mut v["launcher"]
                        };
                        f["iconSize"] =
                            json!((number(&f["iconSize"], 48.) as i32 + delta).clamp(24, 96));
                    }),
                );
                self.redraw();
            }
            Quit => self.quit(),
        }
    }
}
