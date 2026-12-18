use super::*;
impl Drop for Preview {
    fn drop(&mut self) {
        unsafe {
            for token in self.tokens.drain(..) {
                DwmUnregisterThumbnail(token);
            }
        }
    }
}
impl Drop for Deck {
    fn drop(&mut self) {
        self.previews.clear();
        if !self.host.is_null() {
            unsafe {
                DestroyWindow(self.host);
            }
        }
    }
}
impl Preview {
    pub(super) fn new(dest: HWND, key: Hit) -> Option<Self> {
        let Hit(h, pid) = key;
        let mut token = 0;
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(h as HWND, &mut owner);
            if pid == 0 || pid != owner || DwmRegisterThumbnail(dest, h as HWND, &mut token) < 0 {
                return None;
            }
        }
        Some(Self {
            key,
            tokens: vec![token],
            placed: None,
        })
    }
    pub(super) fn place(&mut self, host: HWND, b: R, parts: Vec<R>) -> bool {
        let Hit(hwnd, _) = self.key;
        let mut size = SIZE::default();
        unsafe {
            if DwmQueryThumbnailSourceSize(self.tokens[0], &mut size) < 0
                || size.cx <= 0
                || size.cy <= 0
            {
                return false;
            }
            let placed = (b, size.cx, size.cy, parts);
            if self.placed.as_ref() == Some(&placed) {
                return true;
            }
            let source = crop(size.cx, size.cy, b);
            let parts = &placed.3;
            if parts.is_empty() {
                return false;
            }
            while self.tokens.len() < parts.len() {
                let mut token = 0;
                if DwmRegisterThumbnail(host, hwnd as HWND, &mut token) < 0 {
                    return false;
                }
                self.tokens.push(token);
            }
            for token in self.tokens.drain(parts.len()..) {
                DwmUnregisterThumbnail(token);
            }
            for (&token, &part) in self.tokens.iter().zip(parts) {
                let props = DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION
                        | DWM_TNP_RECTSOURCE
                        | DWM_TNP_VISIBLE
                        | DWM_TNP_OPACITY,
                    rcDestination: RECT {
                        left: part.x,
                        top: part.y,
                        right: part.x + part.w,
                        bottom: part.y + part.h,
                    },
                    rcSource: map_source(source, b, part),
                    opacity: 255,
                    fVisible: 1,
                    fSourceClientAreaOnly: 0,
                };
                if DwmUpdateThumbnailProperties(token, &props) < 0 {
                    return false;
                }
            }
            self.placed = Some(placed);
            true
        }
    }
}
impl Deck {
    pub(super) fn host(&mut self) -> HWND {
        if self.host.is_null() {
            self.host = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                    wide("STATIC").as_ptr(),
                    null(),
                    WS_POPUP | 5,
                    0,
                    0,
                    1,
                    1,
                    null_mut(),
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            };
        }
        self.host
    }
    pub(super) fn arrange(&mut self, overlay: HWND, area: R, scale: f64, rows: &[(Hit, R)]) {
        let host = self.host;
        if host.is_null() {
            return;
        }
        let shapes: Vec<_> = rows
            .iter()
            .filter(|(key, _)| self.previews.iter().any(|p| p.key == *key))
            .map(|(_, b)| *b)
            .collect();
        if self.shapes == shapes && self.area == Some(area) {
            return;
        }
        let reposition = self.area != Some(area) || self.shapes.is_empty();
        self.area = Some(area);
        self.shapes = shapes;
        unsafe {
            if self.shapes.is_empty() {
                ShowWindow(host, SW_HIDE);
                return;
            }
            let mut counts = vec![];
            let mut vertices = vec![];
            for &b in &self.shapes {
                let points = outline(b);
                counts.push(points.len() as i32);
                vertices.extend(points.into_iter().map(|(x, y)| POINT {
                    x: (x * scale as f32).round() as i32,
                    y: (y * scale as f32).round() as i32,
                }));
            }
            let region = CreatePolyPolygonRgn(
                vertices.as_ptr(),
                counts.as_ptr(),
                counts.len() as i32,
                WINDING,
            );
            if region.is_null() || SetWindowRgn(host, region, 1) == 0 {
                if !region.is_null() {
                    DeleteObject(region);
                }
                ShowWindow(host, SW_HIDE);
                self.area = None;
                return;
            }
            if reposition {
                SetWindowPos(
                    host,
                    overlay,
                    area.x,
                    area.y,
                    area.w,
                    area.h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }
}
