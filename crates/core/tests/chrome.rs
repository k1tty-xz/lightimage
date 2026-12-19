use std::path::Path;

use lightimage_core::chrome::{ControlId, Layout, format_taken, info_lines};
use lightimage_core::event::{Command, FileInfo};
use lightimage_core::geometry::{PixelSize, Point, Rect, Size};

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[test]
fn layout_hit_tests() {
    // 96 DPI: the bar is 434 × 44, centered, 20 above the bottom.
    let l = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.0,
    );
    assert_eq!(
        l.toolbar,
        Rect {
            x: 283.0,
            y: 536.0,
            w: 434.0,
            h: 44.0
        }
    );
    let ids: Vec<ControlId> = l.buttons.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        [
            ControlId::ZoomOut,
            ControlId::ZoomIn,
            ControlId::Fit,
            ControlId::RotateLeft,
            ControlId::RotateRight,
            ControlId::Info,
            ControlId::Copy,
            ControlId::ShowInExplorer,
            ControlId::Fullscreen,
        ]
    );
    assert_eq!(
        l.readout,
        Rect {
            x: 327.0,
            y: 540.0,
            w: 56.0,
            h: 36.0
        }
    );
    assert_eq!(l.hit(at(305.0, 558.0)), Some(ControlId::ZoomOut));
    assert_eq!(l.hit(at(355.0, 558.0)), None, "the readout isn't clickable");
    assert_eq!(l.hit(at(405.0, 558.0)), Some(ControlId::ZoomIn));
    assert_eq!(l.hit(at(575.0, 558.0)), Some(ControlId::Info));
    assert_eq!(l.hit(at(695.0, 558.0)), Some(ControlId::Fullscreen));
    assert_eq!(l.hit(at(712.9, 575.9)), Some(ControlId::Fullscreen));
    assert_eq!(l.hit(at(713.0, 558.0)), None);
    assert_eq!(l.hit(at(285.0, 558.0)), None, "the bar's padding");
    assert_eq!(l.hit(at(500.0, 300.0)), None);
    // Nav: 44 squares, 16 from the sides, centered vertically.
    assert_eq!(
        l.previous,
        Some(Rect {
            x: 16.0,
            y: 278.0,
            w: 44.0,
            h: 44.0
        })
    );
    assert_eq!(l.next.unwrap().x, 940.0);
    assert_eq!(l.hit(at(37.0, 300.0)), Some(ControlId::Previous));
    assert_eq!(l.hit(at(963.0, 300.0)), Some(ControlId::Next));

    // 144 DPI: everything 1.5 times as big.
    let l = Layout::new(
        Size {
            w: 1500.0,
            h: 900.0,
        },
        1.5,
    );
    assert_eq!(
        l.toolbar,
        Rect {
            x: 424.5,
            y: 804.0,
            w: 651.0,
            h: 66.0
        }
    );
    let fullscreen = l.buttons.last().unwrap().1;
    assert_eq!(
        fullscreen,
        Rect {
            x: 1015.5,
            y: 810.0,
            w: 54.0,
            h: 54.0
        }
    );
    assert_eq!(l.hit(at(1042.0, 837.0)), Some(ControlId::Fullscreen));
    assert_eq!(l.hit(at(1070.0, 837.0)), None);
    assert_eq!(l.hit(at(56.0, 450.0)), Some(ControlId::Previous));
    assert_eq!(l.hit(at(1444.0, 450.0)), Some(ControlId::Next));
    assert_eq!(l.hit(at(90.0, 450.0)), None);
}

#[test]
fn nav_buttons_look_like_the_toolbars() {
    for scale in [1.0, 1.5] {
        let l = Layout::new(
            Size {
                w: 1000.0,
                h: 600.0,
            },
            scale,
        );
        let (_, toolbar_button) = l.buttons[0];
        for (_, pane) in l.nav() {
            let button = l.nav_button(pane);
            assert_eq!((button.w, button.h), (toolbar_button.w, toolbar_button.h));
            assert_eq!(button.center(), pane.center());
            assert_eq!(button.y - pane.y, toolbar_button.y - l.toolbar.y);
        }
    }
}

#[test]
fn separators_and_notice() {
    let l = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.0,
    );
    assert_eq!(
        l.separators,
        [
            Rect {
                x: 467.0,
                y: 546.0,
                w: 1.0,
                h: 24.0
            },
            Rect {
                x: 552.0,
                y: 546.0,
                w: 1.0,
                h: 24.0
            },
        ]
    );
    assert_eq!(
        l.notice_band(true),
        Rect {
            x: 260.0,
            y: 488.0,
            w: 480.0,
            h: 36.0
        }
    );
}

#[test]
fn info_card_layout() {
    let l = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.0,
    );
    let card = l.info_card(3);
    assert_eq!(
        card.card,
        Rect {
            x: 664.0,
            y: 16.0,
            w: 320.0,
            h: 104.0
        }
    );
    assert_eq!(card.rows.len(), 3);
    assert_eq!(card.rows[0].0.w, 0.0);
    assert_eq!(
        card.rows[0].1,
        Rect {
            x: 680.0,
            y: 32.0,
            w: 288.0,
            h: 20.0
        }
    );
    assert_eq!(
        card.rows[2],
        (
            Rect {
                x: 680.0,
                y: 84.0,
                w: 64.0,
                h: 20.0
            },
            Rect {
                x: 756.0,
                y: 84.0,
                w: 212.0,
                h: 20.0
            }
        )
    );
}

#[test]
fn date_format() {
    assert_eq!(
        format_taken("2026:09:14 19:42:07").as_deref(),
        Some("14 Sep 2026, 19:42")
    );
    assert_eq!(
        format_taken("2025:01:05 07:03:00").as_deref(),
        Some("5 Jan 2025, 07:03")
    );
    assert_eq!(
        format_taken("2024:12:31 23:59:59").as_deref(),
        Some("31 Dec 2024, 23:59")
    );
    for bad in [
        "",
        "garbage",
        "2026:13:14 19:42:07",
        "2026:00:14 19:42:07",
        "2026:09:00 19:42:07",
        "2026:09:32 19:42:07",
        "2026:09:14 24:00:00",
        "2026:09:14 19:60:00",
        "2026-09-14 19:42:07",
        "2026:09:14",
        "    :  :     :  :  ",
    ] {
        assert_eq!(format_taken(bad), None, "{bad:?}");
    }
}

#[test]
fn size_line_units() {
    let lines = |bytes, pixel_size| {
        info_lines(
            Path::new("/d/a.jpg"),
            &FileInfo {
                taken: None,
                camera: None,
                pixel_size,
                file_bytes: bytes,
                folder: "d".to_owned(),
            },
        )[1]
        .1
        .clone()
    };
    let px = Some(PixelSize { w: 4032, h: 3024 });
    assert_eq!(lines(2_831_155, px), "4032 × 3024 · 2.8 MB");
    assert_eq!(lines(1_000_000, None), "1.0 MB");
    assert_eq!(lines(812_400, None), "812.4 KB");
    assert_eq!(lines(999_949, None), "999.9 KB");
    assert_eq!(lines(999_950, None), "1.0 MB");
    assert_eq!(lines(999_999, None), "1.0 MB");
    assert_eq!(lines(48_210_000, px), "4032 × 3024 · 48.2 MB");
}

#[test]
fn notice_band_takes_the_toolbars_place_while_it_is_hidden() {
    let l = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.5,
    );
    let (shown, hidden) = (l.notice_band(true), l.notice_band(false));
    assert_eq!(hidden.y + hidden.h / 2.0, l.toolbar.y + l.toolbar.h / 2.0);
    assert_eq!((hidden.x, hidden.w, hidden.h), (shown.x, shown.w, shown.h));
    assert!(shown.y + shown.h < l.toolbar.y);
}

#[test]
fn hidden_nav_takes_no_hits() {
    let ends = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.0,
    )
    .with_nav(false, true);
    assert_eq!(ends.previous, None);
    assert_eq!(ends.hit(at(37.0, 300.0)), None);
    assert_eq!(ends.hit(at(963.0, 300.0)), Some(ControlId::Next));
    assert_eq!(
        ends.nav().map(|(id, _)| id).collect::<Vec<_>>(),
        [ControlId::Next]
    );
}

#[test]
fn toolbar_has_rotate_buttons() {
    let l = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.0,
    );
    let rect = |id| l.buttons.iter().find(|(b, _)| *b == id).unwrap().1;
    let (fit, left, right) = (
        rect(ControlId::Fit),
        rect(ControlId::RotateLeft),
        rect(ControlId::RotateRight),
    );
    // Fit, a separator, then the two rotate buttons side by side.
    let sep = l.separators[0];
    assert!(fit.x + fit.w < sep.x && sep.x < left.x);
    assert_eq!(left.x + left.w + 4.0, right.x);
    assert!(right.x + right.w < l.separators[1].x);
    assert_eq!(l.hit(left.center()), Some(ControlId::RotateLeft));
    assert_eq!(l.hit(right.center()), Some(ControlId::RotateRight));
    assert_eq!(ControlId::RotateLeft.command(), Command::RotateLeft);
    assert_eq!(ControlId::RotateRight.command(), Command::RotateRight);
}
