// SPDX-License-Identifier: AGPL-3.0-only
use nofish_visuals::{
    Rect,
    glass::{Background, Error, Material, Surface},
    island::sketch,
};

fn strip(material: Material) -> Surface {
    Surface {
        rect: Rect::new(-45, 13, 39, 21),
        scale: 1.25,
        radius: 8.,
        transparency: 0.65,
        material,
        flush_top: false,
    }
}

#[test]
fn material_profiles_and_opaque_center() {
    let mut pixels = vec![0; 61 * 37 * 4];
    for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        p.copy_from_slice(&[
            (i % 61 * 4) as u8,
            (i / 61 * 6) as u8,
            if i % 9 < 3 { 240 } else { 35 },
            255,
        ])
    }
    let bg = Background {
        pixels: &pixels,
        width: 61,
        height: 37,
        screen: Rect::new(-61, 0, 61, 37),
    };
    let mut liquid = vec![240; 39 * 21 * 4];
    let mut frosted = liquid.clone();
    strip(Material::Liquid)
        .render(&mut liquid, Some(bg))
        .unwrap();
    strip(Material::Frosted)
        .render(&mut frosted, Some(bg))
        .unwrap();
    assert_ne!(liquid, frosted);
    for b in [liquid, frosted] {
        assert_eq!(&b[..4], &[0; 4]);
        assert_eq!(b[(10 * 39 + 20) * 4 + 3], 255);
        assert!(
            b.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|&v| v <= p[3]))
        );
    }
}

#[test]
fn transparent_endpoints_and_bad_inputs() {
    let mut s = strip(Material::Transparent);
    let mut dst = vec![42; 39 * 21 * 4];
    s.transparency = 1.;
    s.render(&mut dst, None).unwrap();
    assert!(dst.iter().all(|b| *b == 0));
    s.transparency = 0.;
    s.render(&mut dst, None).unwrap();
    assert_eq!(dst[(10 * 39 + 12) * 4 + 3], 255);
    s.scale = f64::NAN;
    assert_eq!(s.render(&mut dst, None), Err(Error::InvalidGeometry));
    let mut bad = [125; 12];
    assert_eq!(
        strip(Material::Black).render(&mut bad, None),
        Err(Error::InvalidBuffer)
    );
    assert_eq!(bad, [125; 12]);
    let bad = Background {
        pixels: &[0; 3],
        width: 1,
        height: 1,
        screen: Rect::new(0, 0, 1, 1),
    };
    assert_eq!(
        strip(Material::Liquid).render(&mut dst, Some(bad)),
        Err(Error::InvalidBackground)
    );
}

#[test]
fn sketch_keeps_both_eyes_inside_the_capsule() {
    for (w, h) in [(350, 40), (0, 0), (i32::MIN, i32::MAX), (160, 31)] {
        let [body, left, right] = sketch(w, h, 0xffa827f0);
        assert_eq!(body.color, 0xff000000);
        assert!(left.rect.x + left.rect.w < right.rect.x);
        for eye in [left, right] {
            assert_eq!(eye.color, 0xffa827f0);
            assert!(eye.rect.x >= body.radius);
            assert!(eye.rect.x + eye.rect.w <= body.rect.w - body.radius);
            assert!((body.rect.h - 2 * eye.rect.y - eye.rect.h).abs() <= 1);
        }
    }
}
