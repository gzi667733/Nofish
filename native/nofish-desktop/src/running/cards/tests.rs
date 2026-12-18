use super::*;

pub(in crate::running) fn check_restore(d: &mut Desk) {
    let area = physical(r(0, 0, SIDE_WIDTH, 500), d.scale);
    d.card_canvas(area, false);
    let (key, rect) = d.console.cards.layout[0];
    d.console.cards.down = Some(key);
    let bounds = physical(rect, d.scale);
    let release = MSG {
        message: WM_LBUTTONUP,
        lParam: (((bounds.y + bounds.h / 2) << 16) | (bounds.x + bounds.w / 2)) as LPARAM,
        ..Default::default()
    };
    assert!(unsafe { d.card_event(&release) });
    assert!(d.window_fade.is_some(), "card skipped window animation");
}

pub(in crate::running) fn check_layout(d: &mut Desk) {
    // Five windows should remain reachable even with a tall work area.
    let area = physical(r(0, 0, SIDE_WIDTH, 1050), d.scale);
    d.console.tasks.groups.truncate(4);
    for (i, g) in d.console.tasks.groups.iter_mut().enumerate() {
        g.windows[0].hwnd = i + 1;
    }
    let first = d.console.tasks.groups[0].windows[0].clone();
    d.console.tasks.groups[0]
        .windows
        .push(Target { hwnd: 666, ..first });
    let c = d.card_canvas(area, false);
    let deck = &mut d.console.cards;
    let mid = c.height / 2;
    let visible = |deck: &Deck| {
        let mut cards: Vec<_> = deck
            .layout
            .iter()
            .map(|&(Hit(id, _), b)| (b.y, id))
            .collect();
        cards.sort_unstable();
        cards.into_iter().map(|(_, id)| id).collect::<Vec<_>>()
    };
    assert_eq!(visible(deck), [1, 666, 2]);
    assert_eq!(deck.center, 1);
    let upper_icon = deck.badges.iter().find(|(k, _)| *k == Hit(1, 0)).unwrap().1;
    let cx = c.width / 2;
    let slots = deck.stack(c.width, c.height);
    let middle = slots[0].1;
    let upper = slots[1].1;
    let lower = slots[2].1;
    assert!(upper.w == lower.w && upper.h == lower.h && middle.w > upper.w);
    assert_eq!((middle.w, middle.h), CENTER);
    assert_eq!((upper.w, upper.h), OUTER);
    assert!(upper_icon.y + upper_icon.h < middle.y);
    assert_eq!(middle.y - (upper.y + upper.h), 17);
    assert_eq!(lower.y - (middle.y + middle.h), 17);
    assert_eq!(deck.hit_at(cx, middle.y - 6), None);
    assert_eq!(deck.layout.len(), 3);
    assert_eq!(deck.hit_at(cx, middle.y + 2), Some(Hit(666, 0)));
    assert_eq!(deck.hit_at(cx, mid - PITCH), Some(Hit(1, 0)));
    assert!(deck.focus(Some(Hit(666, 0))));
    deck.advance(Instant::now(), true);
    let hovered = deck.stack(c.width, c.height)[0].1;
    assert_eq!(hovered.w, middle.w + 8);
    assert!(hovered.x >= 4 && hovered.x + hovered.w <= c.width - 4);
    assert!(!deck.wheel(cx, mid, -60));
    assert!(deck.wheel(cx, mid, -60));
    let start = deck.tick.unwrap();
    deck.advance(start + std::time::Duration::from_millis(70), false);
    let slots = deck.stack(c.width, c.height);
    let incoming = slots.iter().find(|s| s.0 == 2).unwrap().1;
    assert!(slots[0].1.y < middle.y && incoming.y < lower.y);
    assert!(incoming.w > lower.w && incoming.w < middle.w);
    deck.advance(start + std::time::Duration::from_millis(300), false);
    d.card_canvas(area, false);
    assert_eq!(visible(&d.console.cards), [666, 2, 3]);
    let deck = &mut d.console.cards;
    assert!(deck.wheel(cx, mid, 120));
    let start = deck.tick.unwrap();
    for ms in (0..=240).step_by(10) {
        let deck = &mut d.console.cards;
        deck.advance(start + std::time::Duration::from_millis(ms), false);
        let slots = deck.stack(c.width, c.height);
        if ms == 70 {
            let incoming = slots.iter().find(|s| s.0 == 1).unwrap().1;
            let outgoing = slots.iter().find(|s| s.0 == 2).unwrap().1;
            assert!(incoming.w > upper.w && incoming.y > upper.y);
            assert!(outgoing.w < middle.w && outgoing.y > middle.y);
        }
        d.card_canvas(area, false);
        assert!(visible(&d.console.cards).len() <= 3);
    }
    assert_eq!(visible(&d.console.cards), [1, 666, 2]);
    for (delta, expected) in [(120, [1, 666]), (-12000, [3, 4])] {
        let deck = &mut d.console.cards;
        assert!(deck.wheel(cx, mid, delta));
        deck.advance(Instant::now(), true);
        assert!(!deck.wheel(cx, mid, delta));
        assert!(deck.tick.is_none());
        d.card_canvas(area, false);
        assert_eq!(visible(&d.console.cards), expected);
    }
    d.console.tasks.groups.truncate(1);
    d.card_canvas(area, false);
    assert_eq!(visible(&d.console.cards), [1, 666]);
    assert_eq!(d.console.cards.hit_at(cx, mid), Some(Hit(666, 0)));
    d.console.cards = Deck::default();
}

#[test]
fn overlapping_rounded_thumbnails_are_disjoint() {
    for scale in [1., 1.25, 1.5, 2.] {
        let bands = |b| clip_bands(&outline(b), physical(b, scale), scale);
        let front = bands(r(8, 64, 116, 72));
        let back = bands(r(19, 21, 94, 58));
        let rest = uncovered(back.clone(), &front);
        assert!(!rest.is_empty());
        for a in &front {
            for b in &rest {
                assert!(
                    a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
                );
            }
        }
        assert!(uncovered(back.clone(), &back).is_empty());
    }
}

#[test]
fn crop_covers_landscape_and_portrait() {
    for (w, h) in [(1920, 1080), (400, 900), (500, 500)] {
        let b = crop(w, h, r(0, 0, 100, 65));
        assert!(b.left >= 0 && b.right <= w && b.top >= 0 && b.bottom <= h);
        assert!(((b.right - b.left) * 65 - (b.bottom - b.top) * 100).abs() <= 100);
    }
}

#[test]
fn rounded_preview_preserves_center_and_clips_corners() {
    for scale in [1., 1.25, 1.5, 2., 2.5] {
        for y in [8, 124, 863] {
            let b = r(14, y, 107, 66);
            let full = physical(b, scale);
            let edge = outline(b);
            // The two straight edges must stay level at every stack position.
            for expected_y in [b.y, b.y + b.h] {
                for dx in [13., 94.] {
                    assert!(
                        edge.iter()
                            .any(|&(x, y)| (x - b.x as f32 - dx).abs() < 0.001
                                && (y - expected_y as f32).abs() < 0.001)
                    );
                }
            }
            let parts = clip_bands(&edge, full, scale);
            let center = parts.iter().find(|p| p.h > full.h / 3).unwrap();
            assert_eq!(center.w, full.w);
            let source = crop(1920, 1080, full);
            for pair in parts.windows(2) {
                assert_eq!(pair[0].y + pair[0].h, pair[1].y);
                let a = map_source(source, full, pair[0]);
                let b = map_source(source, full, pair[1]);
                assert_eq!(a.bottom, b.top);
            }
            for p in [parts.first().unwrap(), parts.last().unwrap()] {
                assert!(p.x > full.x && p.x + p.w < full.x + full.w);
            }
        }
    }
}
