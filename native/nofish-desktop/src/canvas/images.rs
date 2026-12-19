use super::*;
#[derive(Default)]
pub struct Images(HashMap<String, Option<Picture>>, Option<Option<Atlas>>);

impl Images {
    // Decode once and retain premultiplied pixels at the original resolution,
    // capped to the atlas size for unusually large shell icons.
    unsafe fn decode(p: *mut GpImage) -> Option<Picture> {
        if p.is_null() {
            return None;
        }
        let (mut w, mut h) = (0, 0);
        GdipGetImageWidth(p, &mut w);
        GdipGetImageHeight(p, &mut h);
        let (w, h) = (w.clamp(1, 192) as i32, h.clamp(1, 192) as i32);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let mut bmp = null_mut();
        let mut g = null_mut();
        let mut ok = false;
        if GdipCreateBitmapFromScan0(w, h, w * 4, PARGB, pixels.as_mut_ptr(), &mut bmp) == 0 {
            if GdipGetImageGraphicsContext(bmp.cast(), &mut g) == 0 {
                GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                ok = GdipDrawImageRectI(g, p, 0, 0, w, h) == 0;
                GdipDeleteGraphics(g);
            }
            GdipDisposeImage(bmp.cast());
        }
        GdipDisposeImage(p);
        ok.then(|| {
            Rc::new(Sprite {
                pixels,
                w: w as usize,
                h: h as usize,
            })
        })
    }
    // GDI+ can flatten a shell HICON against black. Let Windows draw
    // both 32-bit alpha icons and legacy mask icons. White minus black
    // yields the transmitted background, even for opaque black artwork.
    unsafe fn shell_icon(icon: HICON) -> Option<Sprite> {
        let w = GetSystemMetrics(SM_CXICON).clamp(1, 192);
        let h = GetSystemMetrics(SM_CYICON).clamp(1, 192);
        let surface = Surface::new(w, h * 2)?;
        let len = (w * h * 4) as usize;
        std::ptr::write_bytes(surface.bits, 0, len);
        std::ptr::write_bytes(surface.bits.add(len), 255, len);
        let black = DrawIconEx(surface.dc, 0, 0, icon, w, h, 0, null_mut(), DI_NORMAL);
        let white = DrawIconEx(surface.dc, 0, h, icon, w, h, 0, null_mut(), DI_NORMAL);
        if GdiFlush() == 0 || black == 0 || white == 0 {
            return None;
        }
        let (dark, light) = std::slice::from_raw_parts(surface.bits, len * 2).split_at(len);
        let mut pixels = dark.to_vec();
        for (dst, src) in pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(light.as_chunks::<4>().0)
        {
            let alpha = 255 - src[1].saturating_sub(dst[1]);
            dst[3] = alpha;
            for v in &mut dst[..3] {
                *v = (*v).min(alpha);
            }
        }
        Some(Sprite {
            pixels,
            w: w as usize,
            h: h as usize,
        })
    }

    unsafe fn read_shell(path: *const u16, flags: u32) -> Option<Sprite> {
        let mut info = SHFILEINFOW::default();
        if SHGetFileInfoW(
            path,
            0,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON | flags,
        ) == 0
            || info.hIcon.is_null()
        {
            return None;
        }
        let sprite = Self::shell_icon(info.hIcon);
        DestroyIcon(info.hIcon);
        sprite
    }

    pub(crate) fn file_sprite(path: &str) -> Option<Sprite> {
        if path.is_empty() {
            return None;
        }
        if path.starts_with("shell:") {
            return Self::shell_sprite(path);
        }
        unsafe { Self::read_shell(wide(path).as_ptr(), 0) }
    }

    pub(crate) fn package_sprite(app_id: &str) -> Option<Sprite> {
        Self::shell_sprite(&format!(r"shell:AppsFolder\{app_id}"))
    }
    fn shell_sprite(path: &str) -> Option<Sprite> {
        use windows::{
            Win32::{System::Com::CoTaskMemFree, UI::Shell::SHParseDisplayName},
            core::PCWSTR,
        };
        use windows_sys::Win32::UI::Shell::SHGFI_PIDL;
        let path = wide(path);
        unsafe {
            let mut item = null_mut();
            SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut item, 0, None).ok()?;
            if item.is_null() {
                return None;
            }
            let sprite = Self::read_shell(item.cast(), SHGFI_PIDL);
            CoTaskMemFree(Some(item.cast()));
            sprite
        }
    }

    fn usable(s: &Sprite) -> bool {
        s.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 12 && p[..3].iter().any(|b| *b > 16))
    }
    fn resource(path: &str, index: i32) -> Option<Sprite> {
        use windows_sys::Win32::UI::Shell::ExtractIconExW;
        if !std::path::Path::new(path).is_absolute() || path.starts_with(r"\\") || index == -1 {
            return None;
        }
        unsafe {
            let mut icon = null_mut();
            ExtractIconExW(wide(path).as_ptr(), index, &mut icon, null_mut(), 1);
            if icon.is_null() {
                return None;
            }
            let s = Self::shell_icon(icon);
            DestroyIcon(icon);
            s.filter(Self::usable)
        }
    }
    fn shortcut_picture(link: &str, exe: &str) -> Option<Sprite> {
        files::shortcut::program(link)
            .and_then(|l| l.icon)
            .and_then(|(file, i)| Self::resource(&file, i))
            .or_else(|| Self::resource(exe, 0))
            .or_else(|| Self::file_sprite(exe).filter(Self::usable))
            .or_else(|| Self::file_sprite(link).filter(Self::usable))
    }
    fn fetch(&mut self, app: &App, data: &Data) -> Option<Picture> {
        let shortcut = app.target.to_ascii_lowercase().ends_with(".lnk");
        let program_icon =
            shortcut && app.target != app.icon && app.icon.to_ascii_lowercase().ends_with(".exe");
        // 同一启动器的多个链接可各自指定图标。
        let cache_key = if program_icon { &app.target } else { &app.icon };
        if let Some(p) = self.0.get(cache_key) {
            return p.clone();
        }
        if self.0.len() >= 64 {
            self.0.clear();
        }
        unsafe {
            let mut p = null_mut();
            let file = app.cache(&data.root);
            if !program_icon && file.is_file() {
                GdipLoadImageFromFile(wide(file.as_os_str()).as_ptr(), &mut p);
            }
            let p = Self::decode(p)
                .filter(|s| !shortcut || Self::usable(s))
                .or_else(|| {
                    if !shortcut {
                        return Self::file_sprite(&app.target).map(Rc::new);
                    }
                    if program_icon {
                        return Self::shortcut_picture(&app.target, &app.icon).map(Rc::new);
                    }
                    Self::file_sprite(&app.target)
                        .filter(Self::usable)
                        .or_else(|| {
                            let link = files::shortcut::program(&app.target)?;
                            Self::shortcut_picture(&app.target, &link.exe.to_string_lossy())
                        })
                        .map(Rc::new)
                });
            if p.is_some() || !shortcut {
                self.0.insert(cache_key.clone(), p.clone());
            }
            p
        }
    }
}

impl Canvas {
    pub fn snapshot(&self, b: R, png: &[u8]) -> bool {
        self.draw_png(b, png, 24)
    }
    pub fn draw_png(&self, b: R, png: &[u8], max_size: i32) -> bool {
        unsafe {
            use windows::core::Interface;
            if png.is_empty() {
                return false;
            }
            let Some(stream) = windows::Win32::UI::Shell::SHCreateMemStream(Some(png)) else {
                return false;
            };
            let mut image = null_mut();
            if GdipLoadImageFromStream(stream.as_raw(), &mut image) != 0 {
                return false;
            }
            let size = b.w.min(b.h).min(max_size);
            let drawn = GdipDrawImageRectI(
                self.g,
                image,
                b.x + (b.w - size) / 2,
                b.y + (b.h - size) / 2,
                size,
                size,
            ) == 0;
            GdipDisposeImage(image);
            drawn
        }
    }
    pub(crate) fn paint_sprite(&mut self, b: R, image: &Sprite) {
        unsafe {
            GdipFlush(self.g, FlushIntentionSync);
        }
        let (w, h, scale) = (self.w, self.h, self.scale);
        image.paint(self.background(), r(0, 0, w, h), b, scale, 1.);
    }
    pub fn icon(&mut self, images: &mut Images, data: &Data, app: &App, b: R, action: Action) {
        if let Some(image) = images.fetch(app, data) {
            if action == Blank {
                self.paint_sprite(b, &image);
            } else {
                self.icons.push((action, b, image));
            }
        } else {
            self.fill(b, 8, 0xff4379c9);
            self.label(
                b,
                &app.title.chars().take(1).collect::<String>(),
                b.h / 2,
                WHITE,
                1,
                true,
            );
        }
    }

    pub fn artwork(&mut self, images: &mut Images, data: &Data, b: R, action: Action) {
        if let Some(atlas) = images.1.get_or_insert_with(|| Atlas::new(data)).as_ref()
            && let Some(icon) = atlas.0.get(&art_index(data, action))
        {
            self.icons.push((action, b, icon.clone()));
        }
    }
}
fn art_index(data: &Data, action: Action) -> usize {
    match action {
        Go(Launcher) => {
            16 + usize::from(data.settings["appearance"]["launchpadIconFilled"] == true)
        }
        Go(Folder(i)) => {
            let Some(f) = data.folders().get(i) else {
                return 12;
            };
            let row = match text(&f["style"]) {
                "Computer" => 0,
                "Development" => 1,
                "Debugging" => 2,
                "Launcher" => 4,
                _ => 3,
            };
            let col = match text(&f["iconVariant"]) {
                "Line" | "Filled" => 1,
                "Solid" => 2,
                "Accent" => 3,
                _ => 0,
            };
            row * 4 + col
        }
        _ => unreachable!(),
    }
}
struct Atlas(HashMap<usize, Picture>);
impl Atlas {
    // Stream the 4x atlas one row at a time. Retain only the selected variants,
    // in premultiplied BGRA, so animation never has to resample adjacent cells.
    fn new(data: &Data) -> Option<Self> {
        const N: usize = 192;
        let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("../../console.png")));
        let mut reader = decoder.read_info().ok()?;
        if reader.info().size() != (4 * N as u32, 5 * N as u32)
            || reader.output_color_type() != (png::ColorType::Rgba, png::BitDepth::Eight)
        {
            return None;
        }
        let mut tiles = HashMap::new();
        let actions = (0..data.folders().len())
            .map(|i| Go(Folder(i)))
            .chain((data.dock()["showLauncherEntry"] != false).then_some(Go(Launcher)));
        for action in actions {
            tiles
                .entry(art_index(data, action))
                .or_insert_with(|| Vec::with_capacity(N * N * 4));
        }
        for y in 0..5 * N {
            let scan = reader.next_row().ok()??;
            for col in 0..4 {
                if let Some(tile) = tiles.get_mut(&(y / N * 4 + col)) {
                    let start = col * N * 4;
                    for &[r, g, b, a] in scan.data()[start..start + N * 4].as_chunks::<4>().0 {
                        let premul = |n: u8| ((u16::from(n) * u16::from(a) + 127) / 255) as u8;
                        tile.extend_from_slice(&[premul(b), premul(g), premul(r), a]);
                    }
                }
            }
        }
        let mut atlas = HashMap::new();
        for (index, pixels) in tiles {
            atlas.insert(index, Rc::new(Sprite { pixels, w: N, h: N }));
        }
        Some(Self(atlas))
    }
}
