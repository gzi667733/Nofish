// 在编译时嵌入微信赞助码，运行时不读取外部图片或联网请求。
use super::*;

pub(crate) const TAB: (&str, char) = ("赞助", '\u{eb51}');
const CODE: &[u8] = include_bytes!("../../assets/wechat.jpg");

pub(crate) fn draw(c: &mut Canvas, low: u32) {
    c.gradient(r(244, 84, 692, 178), 19, 0xff112437, 0xff27213c);
    c.label(r(278, 123, 406, 51), "支持 Nofish", 30, WHITE, 0, true);
    c.label(
        r(280, 183, 410, 31),
        "谢谢你把 Nofish 留在桌面上。",
        15,
        0xffc6d6ee,
        0,
        false,
    );
    c.draw_png(
        r(710, 85, 176, 176),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/NofishBrand.png"
        )),
        176,
    );
    for (x, y, size) in [(702, 146, 7), (830, 119, 5), (880, 207, 8)] {
        let (x, y, d) = (x as f32, y as f32, size as f32);
        let k = d * 0.24;
        c.card_fill(
            &[
                (x, y - d),
                (x + k, y - k),
                (x + d, y),
                (x + k, y + k),
                (x, y + d),
                (x - k, y + k),
                (x - d, y),
                (x - k, y - k),
            ],
            0xffc4dbff,
        );
    }

    c.label(r(244, 302, 414, 40), "开发者的话", 18, WHITE, 0, true);
    let intro = format!(
        "你好，我是{}，Nofish 的独立开发者。",
        env!("CARGO_PKG_AUTHORS")
    );
    for (y, line) in [
        (358, intro.as_str()),
        (401, "我希望常用的应用和消息触手可及，"),
        (429, "也希望你专心工作时，桌面能安静下来。"),
        (478, "如果 Nofish 让你的桌面更好用，欢迎请我喝杯咖啡。"),
        (506, "每一条建议、每一次反馈，也都是对我的支持。"),
    ] {
        c.label(r(244, y, 426, 28), line, 14, 0xffd1d1da, 0, false);
    }

    wechat(c);
    c.fill(r(244, 592, 692, 1), 0, 0xff252527);
    c.glyph(r(242, 607, 24, 32), '\u{e946}', 14, low);
    c.label(
        r(275, 607, 650, 32),
        "赞赏完全自愿，不影响任何功能的使用。",
        13,
        low,
        0,
        false,
    );
}

fn wechat(c: &mut Canvas) {
    c.fill(r(688, 298, 248, 264), 18, 0xff151518);
    c.label(r(694, 305, 236, 34), "微信扫码支持", 16, WHITE, 1, true);
    c.fill(r(717, 339, 190, 190), 10, WHITE);
    if !draw_code(c) {
        c.label(r(722, 344, 180, 180), "收款码未能显示", 13, INK, 1, false);
    }
    c.label(
        r(690, 532, 244, 24),
        "请核对收款人「不吃鱼pro」",
        12,
        0xffc1c5d0,
        1,
        false,
    );
}

// 校验值随此版原图固定，不能从运行目录中的配置覆盖。
fn verified_code(bytes: &[u8]) -> bool {
    use sha2::{Digest, Sha256};
    const ORIGINAL: [u8; 32] = [
        0x06, 0xf4, 0xd2, 0x5d, 0xbb, 0x76, 0x09, 0x61, 0xf4, 0xc9, 0x6e, 0xf4, 0x2d, 0x2b, 0x52,
        0xad, 0x19, 0x15, 0xd6, 0x2c, 0xa7, 0x71, 0x13, 0xd8, 0x61, 0xd7, 0x6f, 0x95, 0xbe, 0x05,
        0xcd, 0xcc,
    ];
    let actual: [u8; 32] = Sha256::digest(bytes).into();
    actual == ORIGINAL
}

fn draw_code(c: &Canvas) -> bool {
    static VERIFIED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*VERIFIED.get_or_init(|| verified_code(CODE)) {
        return false;
    }

    use windows::core::Interface;
    unsafe {
        let Some(stream) = windows::Win32::UI::Shell::SHCreateMemStream(Some(CODE)) else {
            return false;
        };
        let mut image = null_mut();
        if GdipLoadImageFromStream(stream.as_raw(), &mut image) != 0 {
            return false;
        }
        // 在原图上选择包含完整白边的正方形，保留中心头像和原始码点。
        let (mut w, mut h) = (0, 0);
        let ok = GdipGetImageWidth(image, &mut w) == 0
            && GdipGetImageHeight(image, &mut h) == 0
            && (w, h) == (1272, 1704)
            && GdipDrawImageRectRectI(
                c.g,
                image,
                722,
                344,
                180,
                180,
                312,
                384,
                648,
                648,
                UnitPixel,
                null(),
                0,
                null_mut(),
            ) == 0;
        GdipDisposeImage(image);
        ok
    }
}

#[cfg(test)]
#[test]
fn only_original_code_is_accepted() {
    assert!(verified_code(CODE));
    let mut edited = CODE.to_vec();
    let pos = edited.len() / 2;
    edited[pos] ^= 1;
    assert!(!verified_code(&edited));
    assert!(!verified_code(&[]));
}
