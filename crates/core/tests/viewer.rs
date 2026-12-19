use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use lightimage_core::chrome::{ControlId, Layout};
use lightimage_core::effect::{DecodeRequest, Effect, RequestId};
use lightimage_core::event::{Command, DecodeError, DecodedInfo, Event, FileInfo};
use lightimage_core::frame::{Frame, InfoCard};
use lightimage_core::geometry::{PixelSize, Point, Rect, Rotation, Size, WHEEL_STEP, fit_within};
use lightimage_core::viewer::Viewer;

fn by_name(a: &str, b: &str) -> Ordering {
    a.cmp(b)
}

fn resized(w: f32, h: f32) -> Event {
    Event::Resized {
        viewport: Size { w, h },
    }
}

const fn size(w: u32, h: u32) -> PixelSize {
    PixelSize { w, h }
}

fn decoded(id: RequestId, full: (u32, u32), decoded: (u32, u32)) -> Event {
    Event::Decoded {
        id,
        result: Ok(DecodedInfo {
            full: size(full.0, full.1),
            decoded: size(decoded.0, decoded.1),
            has_alpha: false,
            animated: false,
        }),
    }
}

/// A successful decode of an animated file.
fn animated(id: RequestId, full: (u32, u32), decoded: (u32, u32)) -> Event {
    Event::Decoded {
        id,
        result: Ok(DecodedInfo {
            full: size(full.0, full.1),
            decoded: size(decoded.0, decoded.1),
            has_alpha: false,
            animated: true,
        }),
    }
}

fn file(name: &str) -> PathBuf {
    Path::new("/d").join(name)
}

fn scanned(names: &[&str]) -> Event {
    Event::FolderScanned {
        folder: PathBuf::from("/d"),
        files: names.iter().map(|n| file(n)).collect(),
    }
}

/// A viewer with the given viewport and `a.jpg` open.
fn opened(w: f32, h: f32) -> Viewer {
    let mut v = Viewer::new(by_name);
    v.handle(resized(w, h));
    v.handle(Event::Open(file("a.jpg")));
    v
}

fn decodes(effects: &[Effect]) -> Vec<&DecodeRequest> {
    effects
        .iter()
        .filter_map(|e| match e {
            Effect::Decode(r) => Some(r),
            _ => None,
        })
        .collect()
}

const NO_DECODES: [&DecodeRequest; 0] = [];

fn dest(frame: &Frame) -> Rect {
    frame.image.as_ref().unwrap().dest
}

fn approx(a: f32, b: f32) {
    assert!((a - b).abs() < 1e-3, "{a} != {b}");
}

#[test]
fn open_requests_scan_and_decode() {
    let mut v = Viewer::new(by_name);
    v.handle(resized(1000.0, 600.0));
    let effects = v.handle(Event::Open(file("a.jpg")));
    assert_eq!(
        effects,
        [
            Effect::ScanFolder(PathBuf::from("/d")),
            Effect::Decode(DecodeRequest {
                id: 1,
                path: file("a.jpg"),
                max: Some(size(1000, 600)),
                preload: false,
            }),
            Effect::Redraw,
        ]
    );
}

#[test]
fn display_max_rounds_up_viewport() {
    let mut v = Viewer::new(by_name);
    v.handle(resized(999.4, 600.2));
    let effects = v.handle(Event::Open(file("a.jpg")));
    assert_eq!(decodes(&effects)[0].max, Some(size(1000, 601)));
}

#[test]
fn no_decode_while_zero_viewport() {
    let mut v = Viewer::new(by_name);
    let effects = v.handle(Event::Open(file("a.jpg")));
    assert_eq!(
        effects,
        [Effect::ScanFolder(PathBuf::from("/d")), Effect::Redraw]
    );
    assert_eq!(decodes(&v.handle(resized(1000.0, 0.0))), NO_DECODES);
    let effects = v.handle(resized(1000.0, 600.0));
    assert_eq!(
        decodes(&effects),
        [&DecodeRequest {
            id: 1,
            path: file("a.jpg"),
            max: Some(size(1000, 600)),
            preload: false,
        }]
    );
}

#[test]
fn decoded_shows_fitted_image() {
    let mut v = opened(1000.0, 600.0);
    // 800 × 600 already fills the fitted box, so no re-decode.
    assert_eq!(
        v.handle(decoded(1, (4000, 3000), (800, 600))),
        [Effect::Redraw]
    );
    let frame = v.frame();
    assert_eq!(
        dest(&frame),
        Rect {
            x: 100.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
    assert_eq!(frame.title, "a.jpg");
}

#[test]
fn stale_decode_is_discarded() {
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(&["a.jpg", "b.jpg"]));
    let effects = v.handle(Event::Command(Command::Next));
    assert!(effects.contains(&Effect::Discard(1)));
    assert_eq!(decodes(&effects)[0].id, 2);
    assert_eq!(
        v.handle(decoded(1, (4000, 3000), (800, 600))),
        [Effect::Discard(1)]
    );
    assert!(v.frame().image.is_none());
}

#[test]
fn next_previous_follow_folder() {
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(&["c.jpg", "a.jpg", "b.jpg"]));
    assert_eq!(v.frame().position, Some((1, 3)));
    let effects = v.handle(Event::Command(Command::Next));
    assert_eq!(decodes(&effects)[0].path, file("b.jpg"));
    assert_eq!(v.frame().position, Some((2, 3)));
    v.handle(Event::Command(Command::Next));
    assert_eq!(v.handle(Event::Command(Command::Next)), []);
    let effects = v.handle(Event::Command(Command::Previous));
    assert_eq!(decodes(&effects)[0].path, file("b.jpg"));
    assert_eq!(v.frame().position, Some((2, 3)));
}

#[test]
fn zoom_in_past_decoded_requests_full() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    let first = v.handle(Event::Command(Command::ZoomIn));
    assert_eq!(
        decodes(&first),
        [&DecodeRequest {
            id: 2,
            path: file("a.jpg"),
            max: None,
            preload: false,
        }]
    );
    for _ in 0..5 {
        assert_eq!(
            decodes(&v.handle(Event::Command(Command::ZoomIn))),
            NO_DECODES
        );
    }
    v.handle(decoded(2, (4000, 3000), (4000, 3000)));
    assert_eq!(v.frame().image.unwrap().id, 2);
    assert_eq!(
        decodes(&v.handle(Event::Command(Command::ZoomIn))),
        NO_DECODES
    );
}

#[test]
fn resize_bigger_requests_redecode() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 2400), (1000, 600)));
    let effects = v.handle(resized(2000.0, 1200.0));
    assert_eq!(
        decodes(&effects),
        [&DecodeRequest {
            id: 2,
            path: file("a.jpg"),
            max: Some(size(2000, 1200)),
            preload: false,
        }]
    );

    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 2400), (1000, 600)));
    assert_eq!(decodes(&v.handle(resized(500.0, 300.0))), NO_DECODES);
}

/// Fullscreen adds only the title bar and the taskbar to a maximized window.
#[test]
fn fullscreen_from_maximized_redecodes() {
    for (full, at_first) in [
        ((4032, 3024), (1333, 1000)),
        ((3024, 4032), (750, 1000)),
        // So narrow that its width alone hardly changes.
        ((100, 10000), (10, 1000)),
    ] {
        let mut v = opened(1920.0, 1000.0);
        v.handle(decoded(1, full, at_first));
        let effects = v.handle(resized(1920.0, 1080.0));
        assert_eq!(decodes(&effects)[0].max, Some(size(1920, 1080)));
    }
}

/// Or the viewer would decode the same file over and over.
#[test]
fn a_decode_that_fits_the_window_is_not_repeated() {
    for full in [(4032, 3024), (3024, 4032), (4031, 7), (7, 4031), (3, 2)] {
        for (w, h) in [(1920.0, 1080.0), (1013.4, 611.7), (333.0, 2000.5)] {
            let mut v = Viewer::new(by_name);
            v.handle(resized(w, h));
            let effects = v.handle(Event::Open(file("a.jpg")));
            let fitted = fit_within(size(full.0, full.1), decodes(&effects)[0].max.unwrap());
            let effects = v.handle(decoded(1, full, (fitted.w, fitted.h)));
            assert_eq!(decodes(&effects), NO_DECODES, "{full:?} in {w} x {h}");
        }
    }
}

#[test]
fn huge_image_target_stays_viewport() {
    let mut v = Viewer::new(by_name);
    v.handle(resized(1000.0, 600.0));
    let effects = v.handle(Event::Open(file("a.jpg")));
    assert_eq!(decodes(&effects)[0].max, Some(size(1000, 600)));
    v.handle(decoded(1, (20000, 15000), (800, 600)));
    let effects = v.handle(resized(1600.0, 1200.0));
    assert_eq!(decodes(&effects)[0].max, Some(size(1600, 1200)));
}

#[test]
fn decode_error_shows_message_and_keeps_browsing() {
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(&["a.jpg", "b.jpg", "c.jpg"]));
    v.handle(Event::Command(Command::Next));
    v.handle(Event::Decoded {
        id: 2,
        result: Err(DecodeError::NotFound),
    });
    let frame = v.frame();
    assert_eq!(
        frame.message.as_deref(),
        Some("b.jpg is no longer in this folder")
    );
    assert!(frame.image.is_none());
    let effects = v.handle(Event::Command(Command::Next));
    assert_eq!(decodes(&effects)[0].path, file("c.jpg"));
}

#[test]
fn wheel_zooms_around_pointer() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 2000), (1000, 500)));
    let at = Point { x: 300.0, y: 300.0 };
    let before = dest(&v.frame());
    v.handle(Event::Wheel { notches: 1.0, at });
    let after = dest(&v.frame());
    let (s0, s1) = (before.w / 4000.0, after.w / 4000.0);
    approx(s1, s0 * WHEEL_STEP);
    // The anchor stays put to within the half pixel that snapping may move it.
    let ratio = s1 / s0;
    assert!(((at.x - before.x) * ratio - (at.x - after.x)).abs() <= 0.5);
    assert!(((at.y - before.y) * ratio - (at.y - after.y)).abs() <= 0.5);
}

#[test]
fn double_click_toggles() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    v.handle(Event::DoubleClick(Point { x: 300.0, y: 200.0 }));
    assert_eq!(
        dest(&v.frame()),
        Rect {
            x: -700.0,
            y: -800.0,
            w: 4000.0,
            h: 3000.0
        }
    );
    v.handle(Event::DoubleClick(Point { x: 300.0, y: 200.0 }));
    assert_eq!(
        dest(&v.frame()),
        Rect {
            x: 100.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
}

#[test]
fn opening_resets_view() {
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(&["a.jpg", "b.jpg"]));
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    for _ in 0..3 {
        v.handle(Event::Command(Command::ZoomIn));
    }
    v.handle(Event::DragBy(Point { x: 120.0, y: -80.0 }));
    // b.jpg's preload, already asked for, becomes the current image.
    v.handle(Event::Command(Command::Next));
    v.handle(decoded(2, (4000, 3000), (800, 600)));
    assert_eq!(
        dest(&v.frame()),
        Rect {
            x: 100.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
}

#[test]
fn title_and_position() {
    let names: Vec<String> = (1..=48).map(|i| format!("img{i:02}.jpg")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut v = Viewer::new(by_name);
    v.handle(resized(1000.0, 600.0));
    v.handle(Event::Open(file("img02.jpg")));
    v.handle(scanned(&names));
    let frame = v.frame();
    assert_eq!(frame.title, "img02.jpg");
    assert_eq!(frame.position, Some((2, 48)));
}

#[test]
fn unicode_file_name_title() {
    let mut v = Viewer::new(by_name);
    v.handle(Event::Open(PathBuf::from("C:/Fotos/Größe – Übersicht.png")));
    assert_eq!(v.frame().title, "Größe – Übersicht.png");
}

#[test]
fn resize_during_first_decode_redecodes() {
    let mut v = opened(1000.0, 600.0);
    assert_eq!(decodes(&v.handle(resized(2560.0, 1440.0))), NO_DECODES);
    assert_eq!(
        v.handle(decoded(1, (4000, 3000), (800, 600))),
        [
            Effect::Decode(DecodeRequest {
                id: 2,
                path: file("a.jpg"),
                max: Some(size(2560, 1440)),
                preload: false,
            }),
            Effect::Redraw,
        ]
    );
}

#[test]
fn actual_size_is_exactly_one() {
    // Fit scale 1000 / 3006 is one where `s * (1 / s) != 1.0` in f32.
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (3006, 1000), (1000, 333)));
    v.handle(Event::Command(Command::ActualSize));
    assert_eq!(dest(&v.frame()).w, 3006.0);
}

#[test]
fn failed_full_res_keeps_image() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    let id = decodes(&v.handle(Event::Command(Command::ZoomIn)))[0].id;
    v.handle(Event::Decoded {
        id,
        result: Err(DecodeError::Corrupt {
            detail: "bad".to_owned(),
        }),
    });
    let frame = v.frame();
    assert_eq!(frame.image.unwrap().id, 1);
    assert_eq!(frame.message, None);
}

#[test]
fn current_follows_browsing() {
    let mut v = Viewer::new(by_name);
    assert_eq!(v.current(), None);
    v.handle(resized(1000.0, 600.0));
    v.handle(Event::Open(file("a.jpg")));
    v.handle(scanned(&["a.jpg", "b.jpg"]));
    v.handle(Event::Command(Command::Next));
    assert_eq!(v.current(), Some(file("b.jpg").as_path()));
}

#[test]
fn open_command_shows_dialog() {
    let mut v = Viewer::new(by_name);
    assert_eq!(
        v.handle(Event::Command(Command::Open)),
        [Effect::ShowOpenDialog]
    );
}

#[test]
fn zoom_out_steps_down() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    v.handle(Event::Command(Command::ZoomOut));
    // Fit is 0.2; one step out is 0.2 / 1.25 = 0.16, about the center.
    let d = dest(&v.frame());
    approx(d.w, 640.0);
    approx(d.h, 480.0);
    approx(d.x, 180.0);
    approx(d.y, 60.0);
}

#[test]
fn fit_command_restores_fit() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    v.handle(Event::Command(Command::ActualSize));
    v.handle(Event::DragBy(Point { x: 120.0, y: -80.0 }));
    v.handle(Event::Command(Command::Fit));
    assert_eq!(
        dest(&v.frame()),
        Rect {
            x: 100.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
}

#[test]
fn capped_full_is_not_rerequested() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (40000, 30000), (800, 600)));
    let id = decodes(&v.handle(Event::Command(Command::ZoomIn)))[0].id;
    // The full request came back capped by the largest texture.
    v.handle(decoded(id, (40000, 30000), (16384, 12288)));
    assert_eq!(v.frame().image.unwrap().id, id);
    assert_eq!(
        decodes(&v.handle(Event::Command(Command::ActualSize))),
        NO_DECODES
    );
    assert_eq!(
        decodes(&v.handle(Event::DragBy(Point { x: 5.0, y: 5.0 }))),
        NO_DECODES
    );
}

#[test]
fn failed_full_is_not_retried() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    let id = decodes(&v.handle(Event::Command(Command::ZoomIn)))[0].id;
    v.handle(Event::Decoded {
        id,
        result: Err(DecodeError::Other {
            detail: "out of memory".to_owned(),
        }),
    });
    assert_eq!(
        decodes(&v.handle(Event::Command(Command::ZoomIn))),
        NO_DECODES
    );
    assert_eq!(
        decodes(&v.handle(Event::DragBy(Point { x: 5.0, y: 5.0 }))),
        NO_DECODES
    );
}

#[test]
fn display_redecode_does_not_replace_full() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    let full = decodes(&v.handle(Event::Command(Command::ZoomIn)))[0].id;
    let display = decodes(&v.handle(resized(2000.0, 1200.0)))[0].id;
    v.handle(decoded(full, (4000, 3000), (4000, 3000)));
    // The display decode finishes last: it replaces the display-size image under the
    // full one, which stays on screen.
    assert_eq!(
        v.handle(decoded(display, (4000, 3000), (1600, 1200))),
        [Effect::Discard(1), Effect::Redraw]
    );
    assert_eq!(v.frame().image.unwrap().id, full);
}

#[test]
fn dropped_folder_opens_first_image() {
    let mut v = Viewer::new(by_name);
    v.handle(resized(1000.0, 600.0));
    assert_eq!(
        v.handle(Event::OpenFolder(PathBuf::from("/d"))),
        [Effect::ScanFolder(PathBuf::from("/d"))]
    );
    let effects = v.handle(scanned(&["img3.jpg", "img2.jpg"]));
    assert_eq!(
        decodes(&effects),
        [&DecodeRequest {
            id: 1,
            path: file("img2.jpg"),
            max: Some(size(1000, 600)),
            preload: false,
        }]
    );
    let frame = v.frame();
    assert_eq!(frame.title, "img2.jpg");
    assert_eq!(frame.position, Some((1, 2)));
}

#[test]
fn dropped_empty_folder_shows_message() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    v.handle(Event::OpenFolder(PathBuf::from("/e")));
    let effects = v.handle(Event::FolderScanned {
        folder: PathBuf::from("/e"),
        files: Vec::new(),
    });
    assert_eq!(effects, [Effect::Discard(1), Effect::Redraw]);
    let frame = v.frame();
    assert_eq!(frame.message.as_deref(), Some("No images in this folder"));
    assert!(frame.image.is_none());
    assert_eq!(frame.position, None);
    assert_eq!(v.current(), None);
}

#[test]
fn unsupported_feature_message() {
    let mut v = Viewer::new(by_name);
    v.handle(resized(1000.0, 600.0));
    v.handle(Event::Open(file("photo.hif")));
    v.handle(Event::Decoded {
        id: 1,
        result: Err(DecodeError::UnsupportedFeature { ext: "hif".into() }),
    });
    assert_eq!(
        v.frame().message.as_deref(),
        Some("This HIF file uses a feature lightimage can't decode yet")
    );
}

#[test]
fn unsupported_message() {
    let mut v = Viewer::new(by_name);
    v.handle(resized(1000.0, 600.0));
    v.handle(Event::Open(file("clip.mp4")));
    v.handle(Event::Decoded {
        id: 1,
        result: Err(DecodeError::Unsupported { ext: "mp4".into() }),
    });
    assert_eq!(
        v.frame().message.as_deref(),
        Some("No decoder for MP4 files")
    );
}

fn moved(x: f32, y: f32, now_ms: u64) -> Event {
    Event::PointerMoved {
        at: Point { x, y },
        now_ms,
    }
}

fn tick(now_ms: u64) -> Vec<Effect> {
    vec![Effect::ScheduleTick { at_ms: now_ms }]
}

fn visible(v: &Viewer) -> bool {
    v.frame().controls.is_some()
}

fn cmd(v: &mut Viewer, c: Command) -> Vec<Effect> {
    v.handle(Event::Command(c))
}

/// The center of `id` in a 1000 × 600 viewport at 96 DPI.
fn control(id: ControlId) -> Point {
    let l = Layout::new(
        Size {
            w: 1000.0,
            h: 600.0,
        },
        1.0,
    );
    match id {
        ControlId::Previous => l.previous.unwrap().center(),
        ControlId::Next => l.next.unwrap().center(),
        _ => l.buttons.iter().find(|(b, _)| *b == id).unwrap().1.center(),
    }
}

/// `a.jpg` of `names` open and decoded in a 1000 × 600 viewport.
fn browsing(names: &[&str]) -> Viewer {
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(names));
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    v
}

/// The controls shown at `now_ms`.
fn showing(names: &[&str], now_ms: u64) -> Viewer {
    let mut v = browsing(names);
    v.handle(moved(500.0, 300.0, now_ms));
    v
}

#[test]
fn controls_show_on_pointer_move() {
    let mut v = browsing(&["a.jpg"]);
    assert!(!visible(&v));
    let effects = v.handle(moved(500.0, 300.0, 1000));
    assert_eq!(
        effects,
        [Effect::Redraw, Effect::ScheduleTick { at_ms: 2500 }]
    );
    assert!(visible(&v));
    assert_eq!(v.handle(Event::Tick { now_ms: 2500 }), [Effect::Redraw]);
    assert!(!visible(&v));
}

#[test]
fn pointer_moves_keep_one_tick() {
    let mut v = browsing(&["a.jpg"]);
    let mut scheduled = Vec::new();
    for t in (0..=200).step_by(8) {
        for e in v.handle(moved(500.0 + t as f32, 300.0, t)) {
            if let Effect::ScheduleTick { at_ms } = e {
                scheduled.push(at_ms);
            }
        }
    }
    assert_eq!(scheduled, [1500], "one ScheduleTick during the moves");
}

#[test]
fn controls_hide_after_1500ms() {
    let mut v = browsing(&["a.jpg"]);
    v.handle(moved(500.0, 300.0, 0));
    // Moving again restarts the wait. The tick already due at 1500 re-arms it.
    assert_eq!(v.handle(moved(510.0, 300.0, 1000)), []);
    assert_eq!(v.handle(Event::Tick { now_ms: 1500 }), tick(2500));
    assert!(visible(&v));
    assert!(
        v.handle(Event::Tick { now_ms: 2499 })
            .contains(&tick(2500)[0])
    );
    assert!(visible(&v));
    assert_eq!(v.handle(Event::Tick { now_ms: 2500 }), [Effect::Redraw]);
    assert!(!visible(&v));
}

#[test]
fn hover_keeps_controls() {
    let mut v = showing(&["a.jpg"], 0);
    let over = control(ControlId::Fullscreen);
    v.handle(moved(over.x, over.y, 100));
    assert_eq!(
        v.frame().controls.unwrap().hovered,
        Some(ControlId::Fullscreen)
    );
    // Hovered, the controls wait for no tick.
    assert_eq!(v.handle(Event::Tick { now_ms: 1500 }), []);
    assert_eq!(v.handle(Event::Tick { now_ms: 50_000 }), []);
    assert!(visible(&v));
    // Off the control, the wait starts again.
    let effects = v.handle(moved(500.0, 300.0, 50_000));
    assert!(effects.contains(&Effect::ScheduleTick { at_ms: 51_500 }));
    assert_eq!(v.frame().controls.unwrap().hovered, None);
    v.handle(Event::Tick { now_ms: 51_500 });
    assert!(!visible(&v));
}

#[test]
fn pointer_left_clears_hover() {
    let mut v = showing(&["a.jpg"], 0);
    let over = control(ControlId::Copy);
    v.handle(moved(over.x, over.y, 100));
    // The tick still pending at 1500 comes first and re-arms for 1600.
    assert_eq!(v.handle(Event::PointerLeft), [Effect::Redraw]);
    assert_eq!(v.frame().controls.unwrap().hovered, None);
    assert_eq!(v.handle(Event::Tick { now_ms: 1500 }), tick(1600));
}

#[test]
fn keys_do_not_show_controls() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    for c in [
        Command::ZoomIn,
        Command::ZoomOut,
        Command::Fit,
        Command::ActualSize,
        Command::Next,
        Command::Previous,
    ] {
        let effects = cmd(&mut v, c);
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::ScheduleTick { .. })),
            "{c:?}"
        );
        assert_eq!(v.frame().controls, None, "{c:?}");
    }
}

#[test]
fn click_maps_to_command() {
    let mut v = showing(&["a.jpg", "b.jpg"], 0);
    assert_eq!(
        v.handle(Event::Click(control(ControlId::Copy))),
        [Effect::CopyImage(file("a.jpg"))]
    );
    assert_eq!(
        v.handle(Event::Click(control(ControlId::ShowInExplorer))),
        [Effect::ShowInExplorer(file("a.jpg"))]
    );
    assert_eq!(
        v.handle(Event::Click(control(ControlId::Fullscreen))),
        [Effect::SetFullscreen(true)]
    );
    v.handle(Event::Click(control(ControlId::ZoomIn)));
    assert_eq!(v.frame().controls.unwrap().zoom_label, "25%");
    v.handle(Event::Click(control(ControlId::Fit)));
    assert_eq!(v.frame().controls.unwrap().zoom_label, "Fit");
    v.handle(Event::Click(control(ControlId::Next)));
    assert_eq!(v.current(), Some(file("b.jpg").as_path()));
    assert_eq!(v.handle(Event::Click(Point { x: 500.0, y: 300.0 })), []);
}

#[test]
fn hidden_controls_take_no_clicks() {
    let mut v = showing(&["a.jpg"], 0);
    v.handle(Event::Tick { now_ms: 1500 });
    assert_eq!(v.frame().controls, None);
    assert_eq!(v.handle(Event::Click(control(ControlId::Copy))), []);
}

#[test]
fn nav_hidden_at_ends() {
    let mut v = showing(&["a.jpg", "b.jpg", "c.jpg"], 0);
    let nav = |v: &Viewer| {
        let l = v.frame().layout;
        (l.previous.is_some(), l.next.is_some())
    };
    assert_eq!(nav(&v), (false, true));
    // The hidden previous button isn't there to hover or click.
    let previous = control(ControlId::Previous);
    v.handle(moved(previous.x, previous.y, 10));
    assert_eq!(v.frame().controls.unwrap().hovered, None);
    assert_eq!(v.handle(Event::Click(previous)), []);
    cmd(&mut v, Command::Next);
    assert_eq!(nav(&v), (true, true));
    cmd(&mut v, Command::Next);
    assert_eq!(nav(&v), (true, false));
    let next = control(ControlId::Next);
    v.handle(moved(next.x, next.y, 20));
    assert_eq!(v.frame().controls.unwrap().hovered, None);
}

#[test]
fn notice_lasts_2500ms() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    let effects = v.handle(Event::PathCopied(true));
    // The clock starts at the next tick, which is due at once.
    assert!(effects.contains(&Effect::ScheduleTick { at_ms: 0 }));
    assert_eq!(v.handle(Event::Tick { now_ms: 7000 }), tick(9500));
    assert_eq!(v.handle(Event::Tick { now_ms: 9499 }), tick(9500));
    assert!(v.frame().notice.is_some());
    assert_eq!(v.handle(Event::Tick { now_ms: 9500 }), [Effect::Redraw]);
    assert_eq!(v.frame().notice, None);
}

#[test]
fn copy_notices() {
    let mut v = browsing(&["a.jpg"]);
    assert_eq!(
        cmd(&mut v, Command::Copy),
        [Effect::CopyImage(file("a.jpg"))]
    );
    assert_eq!(v.frame().notice, None);
    v.handle(Event::Copied { result: Ok(()) });
    assert_eq!(v.frame().notice.as_deref(), Some("Image copied"));
    v.handle(Event::Copied {
        result: Err("out of memory".to_owned()),
    });
    assert_eq!(v.frame().notice.as_deref(), Some("Couldn't copy the image"));
}

#[test]
fn copy_path_notice_says_what_came_of_it() {
    let mut v = browsing(&["a.jpg"]);
    assert_eq!(
        cmd(&mut v, Command::CopyPath),
        [Effect::CopyPath(file("a.jpg"))]
    );
    assert_eq!(v.frame().notice, None);
    v.handle(Event::PathCopied(true));
    assert_eq!(v.frame().notice.as_deref(), Some("Path copied"));
    v.handle(Event::PathCopied(false));
    assert_eq!(v.frame().notice.as_deref(), Some("Couldn't copy the path"));
}

#[test]
fn show_in_explorer_command() {
    let mut v = browsing(&["a.jpg"]);
    assert_eq!(
        cmd(&mut v, Command::ShowInExplorer),
        [Effect::ShowInExplorer(file("a.jpg"))]
    );
    let mut empty = Viewer::new(by_name);
    for c in [
        Command::ShowInExplorer,
        Command::Copy,
        Command::CopyPath,
        Command::ToggleInfo,
    ] {
        assert_eq!(cmd(&mut empty, c), [], "{c:?}");
    }
}

fn info_read(name: &str, info: FileInfo) -> Event {
    Event::InfoRead {
        path: file(name),
        info,
    }
}

fn lines(pairs: &[(&str, &str)]) -> InfoCard {
    InfoCard {
        lines: pairs
            .iter()
            .map(|(l, v)| ((*l).to_owned(), (*v).to_owned()))
            .collect(),
    }
}

#[test]
fn info_card_reads_once_per_image() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    let effects = cmd(&mut v, Command::ToggleInfo);
    assert_eq!(effects, [Effect::ReadInfo(file("a.jpg")), Effect::Redraw]);
    assert_eq!(v.frame().info, None, "nothing to show before it is read");
    let info = FileInfo {
        taken: Some("2026:09:14 19:42:07".to_owned()),
        camera: Some("iPhone 16 Pro".to_owned()),
        pixel_size: Some(PixelSize { w: 4032, h: 3024 }),
        file_bytes: 2_831_155,
        folder: "Pictures\\Lake trip".to_owned(),
    };
    assert_eq!(v.handle(info_read("a.jpg", info.clone())), [Effect::Redraw]);
    assert_eq!(
        v.frame().info.unwrap(),
        lines(&[
            ("", "a.jpg"),
            ("Taken", "14 Sep 2026, 19:42"),
            ("Camera", "iPhone 16 Pro"),
            ("Size", "4032 × 3024 · 2.8 MB"),
            ("Folder", "Pictures\\Lake trip"),
        ])
    );
    assert_eq!(cmd(&mut v, Command::ToggleInfo), [Effect::Redraw]);
    assert_eq!(v.frame().info, None);
    // Reopened, the old lines are gone and the file is read again.
    assert_eq!(
        cmd(&mut v, Command::ToggleInfo),
        [Effect::ReadInfo(file("a.jpg")), Effect::Redraw]
    );
    assert_eq!(v.frame().info, None);
    // While open, the next image is read too.
    let effects = cmd(&mut v, Command::Next);
    assert!(effects.contains(&Effect::ReadInfo(file("b.jpg"))));
    // A late answer for another file is ignored.
    assert_eq!(v.handle(info_read("a.jpg", info)), []);
}

#[test]
fn info_lines_skip_missing() {
    let mut v = browsing(&["a.jpg"]);
    cmd(&mut v, Command::ToggleInfo);
    v.handle(info_read(
        "a.jpg",
        FileInfo {
            taken: Some("not a date".to_owned()),
            camera: None,
            pixel_size: None,
            file_bytes: 812_400,
            folder: "Pictures".to_owned(),
        },
    ));
    assert_eq!(
        v.frame().info.unwrap(),
        lines(&[("", "a.jpg"), ("Size", "812.4 KB"), ("Folder", "Pictures")])
    );
}

#[test]
fn escape_closes_card_then_fullscreen() {
    let mut v = browsing(&["a.jpg"]);
    assert_eq!(cmd(&mut v, Command::Escape), []);
    v.handle(Event::FullscreenChanged(true));
    cmd(&mut v, Command::ToggleInfo);
    assert_eq!(cmd(&mut v, Command::Escape), [Effect::Redraw]);
    assert_eq!(v.frame().info, None);
    assert_eq!(cmd(&mut v, Command::Escape), [Effect::SetFullscreen(false)]);
}

#[test]
fn fullscreen_toggles() {
    let mut v = showing(&["a.jpg"], 0);
    assert!(!v.frame().controls.unwrap().fullscreen);
    assert_eq!(
        cmd(&mut v, Command::ToggleFullscreen),
        [Effect::SetFullscreen(true)]
    );
    assert_eq!(v.handle(Event::FullscreenChanged(true)), [Effect::Redraw]);
    assert!(v.frame().controls.unwrap().fullscreen);
    assert_eq!(
        cmd(&mut v, Command::ToggleFullscreen),
        [Effect::SetFullscreen(false)]
    );
}

#[test]
fn hit_testing_follows_dpi_scale() {
    let mut v = opened(1500.0, 900.0);
    v.handle(scanned(&["a.jpg"]));
    v.handle(decoded(1, (4000, 3000), (1200, 900)));
    v.set_dpi_scale(1.5);
    v.handle(moved(750.0, 450.0, 0));
    let l = Layout::new(
        Size {
            w: 1500.0,
            h: 900.0,
        },
        1.5,
    );
    let fullscreen = l.buttons.last().unwrap().1.center();
    assert_eq!(
        v.handle(Event::Click(fullscreen)),
        [Effect::SetFullscreen(true)]
    );
}

#[test]
fn frame_layout_is_the_one_clicks_hit() {
    let mut v = showing(&["a.jpg", "b.jpg"], 1000);
    v.set_dpi_scale(1.5);
    v.handle(resized(1200.0, 700.0));
    let layout = v.frame().layout;
    assert_eq!(
        layout,
        Layout::new(
            Size {
                w: 1200.0,
                h: 700.0
            },
            1.5
        )
        .with_nav(false, true)
    );
    let zoom_in = layout
        .buttons
        .iter()
        .find(|(b, _)| *b == ControlId::ZoomIn)
        .unwrap()
        .1
        .center();
    v.handle(moved(zoom_in.x, zoom_in.y, 1100));
    v.handle(Event::Click(zoom_in));
    assert_ne!(v.frame().controls.unwrap().zoom_label, "Fit");
}

#[test]
fn hovered_matches_frame() {
    let mut v = showing(&["a.jpg"], 0);
    assert_eq!(v.hovered(), None);
    let over = control(ControlId::Fullscreen);
    v.handle(moved(over.x, over.y, 100));
    assert_eq!(v.hovered(), Some(ControlId::Fullscreen));
    assert_eq!(v.hovered(), v.frame().controls.and_then(|c| c.hovered));
    v.handle(Event::PointerLeft);
    v.handle(Event::Tick { now_ms: 5000 });
    assert_eq!(v.frame().controls, None);
    assert_eq!(v.hovered(), None);
}

#[test]
fn resize_clears_hover() {
    let mut v = showing(&["a.jpg"], 0);
    let over = control(ControlId::Fullscreen);
    v.handle(moved(over.x, over.y, 100));
    assert_eq!(
        v.frame().controls.unwrap().hovered,
        Some(ControlId::Fullscreen)
    );
    // Entering fullscreen resizes the viewport under a still pointer.
    v.handle(resized(1000.0, 650.0));
    assert_eq!(v.frame().controls.unwrap().hovered, None);
    v.handle(Event::Tick { now_ms: 1600 });
    assert_eq!(v.frame().controls, None);
}

#[test]
fn hover_on_a_nav_button_that_hides_is_dropped() {
    let mut v = showing(&["a.jpg", "b.jpg"], 0);
    let next = control(ControlId::Next);
    v.handle(moved(next.x, next.y, 100));
    assert_eq!(v.frame().controls.unwrap().hovered, Some(ControlId::Next));
    // Onto the last image: the next button goes, and so does its hover.
    v.handle(Event::Click(next));
    assert_eq!(v.current(), Some(file("b.jpg").as_path()));
    assert_eq!(v.frame().controls.unwrap().hovered, None);
    v.handle(Event::Tick { now_ms: 1600 });
    assert_eq!(v.frame().controls, None);
}

#[test]
fn info_card_keeps_its_lines_until_the_next_read() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::ToggleInfo);
    let info = FileInfo {
        taken: None,
        camera: None,
        pixel_size: None,
        file_bytes: 1000,
        folder: "Pictures".to_owned(),
    };
    v.handle(info_read("a.jpg", info.clone()));
    let a = lines(&[("", "a.jpg"), ("Size", "1.0 KB"), ("Folder", "Pictures")]);
    assert_eq!(v.frame().info.unwrap(), a);
    cmd(&mut v, Command::Next);
    assert_eq!(v.frame().info.unwrap(), a, "no blink while b.jpg is read");
    v.handle(info_read("b.jpg", info));
    assert_eq!(
        v.frame().info.unwrap(),
        lines(&[("", "b.jpg"), ("Size", "1.0 KB"), ("Folder", "Pictures")])
    );
}

#[test]
fn info_card_closes_on_an_empty_folder() {
    let mut v = browsing(&["a.jpg"]);
    cmd(&mut v, Command::ToggleInfo);
    v.handle(info_read(
        "a.jpg",
        FileInfo {
            taken: None,
            camera: None,
            pixel_size: None,
            file_bytes: 1000,
            folder: "Pictures".to_owned(),
        },
    ));
    v.handle(Event::OpenFolder(PathBuf::from("/e")));
    v.handle(Event::FolderScanned {
        folder: PathBuf::from("/e"),
        files: Vec::new(),
    });
    assert_eq!(v.frame().info, None);
    // Closed, so the next file opened isn't read for it.
    let effects = v.handle(Event::Open(file("z.jpg")));
    assert!(!effects.iter().any(|e| matches!(e, Effect::ReadInfo(_))));
}

#[test]
fn only_browsing_zoom_and_rotation_repeat() {
    let repeats = [
        Command::Previous,
        Command::Next,
        Command::ZoomIn,
        Command::ZoomOut,
        Command::RotateRight,
        Command::RotateLeft,
    ];
    for c in [
        Command::Next,
        Command::Previous,
        Command::ZoomIn,
        Command::ZoomOut,
        Command::Fit,
        Command::ActualSize,
        Command::Open,
        Command::Copy,
        Command::CopyPath,
        Command::ShowInExplorer,
        Command::ToggleFullscreen,
        Command::Escape,
        Command::ToggleInfo,
        Command::RotateRight,
        Command::RotateLeft,
    ] {
        assert_eq!(c.repeats(), repeats.contains(&c), "{c:?}");
    }
    assert_eq!(ControlId::Copy.command(), Command::Copy);
    assert_eq!(ControlId::Next.command(), Command::Next);
}

fn rotation(v: &Viewer) -> Rotation {
    v.frame().image.unwrap().rotation
}

#[test]
fn rotate_right_shows_rotated() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    // 4000 × 3000 turned is 3000 × 4000, fitted to 450 × 600; 800 decoded wide is
    // still sharp enough.
    assert_eq!(cmd(&mut v, Command::RotateRight), [Effect::Redraw]);
    assert_eq!(rotation(&v), Rotation::R90);
    let r = dest(&v.frame());
    for (a, b) in [(r.x, 275.0), (r.y, 0.0), (r.w, 450.0), (r.h, 600.0)] {
        approx(a, b);
    }
    cmd(&mut v, Command::RotateLeft);
    cmd(&mut v, Command::RotateLeft);
    assert_eq!(rotation(&v), Rotation::R270);
    // Turning a zoomed image fits it again.
    cmd(&mut v, Command::ZoomIn);
    cmd(&mut v, Command::RotateRight);
    assert_eq!(dest(&v.frame()).w, 800.0);
    // Nothing to turn without an image.
    let mut empty = Viewer::new(by_name);
    assert_eq!(cmd(&mut empty, Command::RotateRight), []);
}

#[test]
fn four_rights_is_none() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    for _ in 0..4 {
        cmd(&mut v, Command::RotateRight);
    }
    assert_eq!(rotation(&v), Rotation::R0);
}

/// Shows the image `effects` asked to decode, 4000 × 3000.
fn decode_shown(v: &mut Viewer, effects: &[Effect]) {
    let id = decodes(effects)[0].id;
    v.handle(decoded(id, (4000, 3000), (800, 600)));
}

#[test]
fn rotation_resets_on_next() {
    // Another image always shows upright, without asking anything.
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::RotateRight);
    // b.jpg's preload, already asked for, becomes the current image.
    assert_eq!(decodes(&cmd(&mut v, Command::Next)), NO_DECODES);
    v.handle(decoded(2, (4000, 3000), (800, 600)));
    assert_eq!(rotation(&v), Rotation::R0);
    cmd(&mut v, Command::RotateLeft);
    let effects = v.handle(Event::Open(file("c.jpg")));
    assert_eq!(decodes(&effects)[0].path, file("c.jpg"));
    decode_shown(&mut v, &effects);
    assert_eq!(rotation(&v), Rotation::R0);
}

#[test]
fn rescanning_the_current_folder_keeps_the_rotation() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::RotateRight);
    v.handle(scanned(&["a.jpg", "b.jpg", "c.jpg"]));
    assert_eq!(rotation(&v), Rotation::R90);
}

#[test]
fn opening_a_folder_resets_the_rotation() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::RotateRight);
    v.handle(Event::OpenFolder(PathBuf::from("/e")));
    let effects = v.handle(Event::FolderScanned {
        folder: PathBuf::from("/e"),
        files: vec![Path::new("/e").join("x.jpg")],
    });
    decode_shown(&mut v, &effects);
    assert_eq!(rotation(&v), Rotation::R0);
}

#[test]
fn rotation_changes_display_max_axes() {
    let mut v = opened(1000.0, 600.0);
    // A portrait 3000 × 4000 fits a 1000 × 600 window at 450 × 600.
    v.handle(decoded(1, (3000, 4000), (450, 600)));
    // Turned, it is 4000 × 3000 on screen, 800 × 600: the decode must fit 600 × 1000.
    let effects = cmd(&mut v, Command::RotateRight);
    assert_eq!(
        decodes(&effects),
        [&DecodeRequest {
            id: 2,
            path: file("a.jpg"),
            max: Some(size(600, 1000)),
            preload: false,
        }]
    );
    v.handle(decoded(2, (3000, 4000), (600, 800)));
    assert_eq!(dest(&v.frame()).w, 800.0);
    // Back upright, the sharper decode is kept.
    assert_eq!(cmd(&mut v, Command::RotateLeft), [Effect::Redraw]);
    // A resize while turned decodes for the turned axes too.
    assert_eq!(cmd(&mut v, Command::RotateRight), [Effect::Redraw]);
    let effects = v.handle(resized(3000.0, 2000.0));
    assert_eq!(decodes(&effects)[0].max, Some(size(2000, 3000)));
}

/// The preload request among `effects`.
fn preload(effects: &[Effect]) -> Option<&DecodeRequest> {
    let preloads: Vec<_> = decodes(effects).into_iter().filter(|r| r.preload).collect();
    assert!(preloads.len() <= 1, "{effects:?}");
    preloads.first().copied()
}

/// The current-image decodes among `effects`.
fn current_decodes(effects: &[Effect]) -> Vec<&DecodeRequest> {
    decodes(effects)
        .into_iter()
        .filter(|r| !r.preload)
        .collect()
}

#[test]
fn preload_after_current_arrives() {
    let mut v = opened(1000.0, 600.0);
    // Before the current image arrives, nothing is preloaded.
    assert_eq!(preload(&v.handle(scanned(&["a.jpg", "b.jpg"]))), None);
    assert_eq!(
        v.handle(decoded(1, (4000, 3000), (800, 600))),
        [
            Effect::Decode(DecodeRequest {
                id: 2,
                path: file("b.jpg"),
                max: Some(size(1000, 600)),
                preload: true,
            }),
            Effect::Redraw,
        ]
    );
    // Its arrival changes nothing on screen.
    assert_eq!(v.handle(decoded(2, (4000, 3000), (800, 600))), []);
    assert_eq!(v.frame().image.unwrap().id, 1);

    // The folder's list arriving after the image preloads then.
    let mut v = opened(1000.0, 600.0);
    assert_eq!(
        preload(&v.handle(decoded(1, (4000, 3000), (800, 600)))),
        None
    );
    let effects = v.handle(scanned(&["a.jpg", "b.jpg"]));
    assert_eq!(preload(&effects).unwrap().path, file("b.jpg"));

    // A turned image preloads its neighbour upright.
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (3000, 4000), (450, 600)));
    let effects = cmd(&mut v, Command::RotateRight);
    v.handle(decoded(decodes(&effects)[0].id, (3000, 4000), (600, 800)));
    let effects = v.handle(scanned(&["a.jpg", "b.jpg"]));
    assert_eq!(preload(&effects).unwrap().max, Some(size(1000, 600)));

    // Nothing past the last image, after an error or without a viewport.
    let mut v = browsing(&["a.jpg"]);
    assert_eq!(preload(&v.handle(scanned(&["a.jpg"]))), None);
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(&["a.jpg", "b.jpg"]));
    let failed = Event::Decoded {
        id: 1,
        result: Err(DecodeError::NotFound),
    };
    assert_eq!(preload(&v.handle(failed)), None);
    let mut v = opened(1000.0, 600.0);
    v.handle(scanned(&["a.jpg", "b.jpg"]));
    v.handle(resized(0.0, 0.0));
    assert_eq!(
        preload(&v.handle(decoded(1, (4000, 3000), (800, 600)))),
        None
    );
}

#[test]
fn step_uses_arrived_preload_without_decode() {
    let mut v = browsing(&["a.jpg", "b.jpg", "c.jpg"]);
    v.handle(decoded(2, (3000, 4000), (450, 600)));
    cmd(&mut v, Command::RotateRight);
    let effects = cmd(&mut v, Command::Next);
    assert_eq!(current_decodes(&effects), NO_DECODES);
    assert!(effects.contains(&Effect::Discard(1)));
    assert!(effects.contains(&Effect::Redraw));
    // It shows at once, upright, and the next one is preloaded.
    let image = v.frame().image.unwrap();
    assert_eq!((image.id, image.rotation), (2, Rotation::R0));
    approx(dest(&v.frame()).w, 450.0);
    assert_eq!(v.frame().title, "b.jpg");
    assert_eq!(preload(&effects).unwrap().path, file("c.jpg"));

    // A preload that failed shows its error at once, and preloads nothing.
    let mut v = browsing(&["a.jpg", "b.jpg", "c.jpg"]);
    let failed = Event::Decoded {
        id: 2,
        result: Err(DecodeError::NotFound),
    };
    assert_eq!(v.handle(failed), []);
    let effects = cmd(&mut v, Command::Next);
    assert_eq!(decodes(&effects), NO_DECODES);
    assert_eq!(
        v.frame().message.as_deref(),
        Some("b.jpg is no longer in this folder")
    );
}

#[test]
fn step_adopts_inflight_preload() {
    let mut v = browsing(&["a.jpg", "b.jpg", "c.jpg"]);
    let effects = cmd(&mut v, Command::Next);
    assert_eq!(decodes(&effects), NO_DECODES);
    assert!(!effects.contains(&Effect::Discard(2)));
    assert_eq!(v.frame().image.unwrap().id, 1);
    // The preload's result is the current image's.
    let effects = v.handle(decoded(2, (4000, 3000), (800, 600)));
    assert!(effects.contains(&Effect::Discard(1)));
    assert_eq!(v.frame().image.unwrap().id, 2);
    assert!(effects.contains(&Effect::Redraw));
    assert_eq!(preload(&effects).unwrap().path, file("c.jpg"));
}

#[test]
fn the_old_picture_stays_as_it_was_until_the_next_arrives() {
    let mut v = browsing(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    cmd(&mut v, Command::RotateRight);
    cmd(&mut v, Command::ZoomOut);
    let before = v.frame().image.unwrap();
    // Two steps, faster than anything decodes.
    for _ in 0..2 {
        let effects = cmd(&mut v, Command::Next);
        assert!(!effects.contains(&Effect::Discard(1)));
        let image = v.frame().image.unwrap();
        assert_eq!(
            (image.id, image.dest, image.rotation),
            (1, before.dest, Rotation::R90)
        );
    }
    assert_eq!(v.frame().title, "c.jpg");
    // It is only looked at: keys act on the new file, which isn't here yet.
    assert_eq!(cmd(&mut v, Command::ZoomIn), []);
    assert_eq!(cmd(&mut v, Command::RotateRight), []);
    let effects = v.handle(decoded(3, (4000, 3000), (800, 600)));
    assert!(effects.contains(&Effect::Discard(1)));
    let image = v.frame().image.unwrap();
    assert_eq!((image.id, image.rotation), (3, Rotation::R0));
}

#[test]
fn the_old_picture_goes_when_the_next_fails_or_there_is_none() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::Next);
    let effects = v.handle(Event::Decoded {
        id: 2,
        result: Err(DecodeError::NotFound),
    });
    assert!(effects.contains(&Effect::Discard(1)));
    assert!(v.frame().image.is_none());
    assert!(v.frame().message.is_some());

    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::Next);
    v.handle(Event::OpenFolder(PathBuf::from("/e")));
    let effects = v.handle(Event::FolderScanned {
        folder: PathBuf::from("/e"),
        files: Vec::new(),
    });
    assert!(effects.contains(&Effect::Discard(1)));
    assert!(v.frame().image.is_none());
}

#[test]
fn reverse_direction_discards_preload() {
    let mut v = browsing(&["a.jpg", "b.jpg", "c.jpg", "d.jpg"]);
    cmd(&mut v, Command::Next);
    v.handle(decoded(2, (4000, 3000), (800, 600)));
    cmd(&mut v, Command::Next);
    let effects = v.handle(decoded(3, (4000, 3000), (800, 600)));
    assert_eq!(preload(&effects).unwrap().id, 4);
    // Going back: the preloaded d.jpg goes and b.jpg is decoded.
    let effects = cmd(&mut v, Command::Previous);
    assert!(effects.contains(&Effect::Discard(4)));
    assert!(!effects.contains(&Effect::Discard(3)));
    let current = current_decodes(&effects);
    assert_eq!((current.len(), &current[0].path), (1, &file("b.jpg")));
    // The direction of travel is now backwards.
    let effects = v.handle(decoded(current[0].id, (4000, 3000), (800, 600)));
    assert!(effects.contains(&Effect::Discard(3)));
    assert_eq!(preload(&effects).unwrap().path, file("a.jpg"));
}

#[test]
fn held_key_never_more_than_one_preload() {
    let names: Vec<String> = (0..12).map(|i| format!("{i:02}.jpg")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut v = opened(1000.0, 600.0);
    v.handle(Event::Open(file(names[0])));
    v.handle(scanned(&names));
    // Requests sent and not yet answered or discarded, and whether each is a preload.
    let mut outstanding: Vec<(RequestId, bool)> = Vec::new();
    let mut preloads_sent = 0;
    let mut track = |effects: &[Effect], outstanding: &mut Vec<(RequestId, bool)>| {
        for effect in effects {
            match effect {
                Effect::Decode(r) => {
                    preloads_sent += usize::from(r.preload);
                    outstanding.push((r.id, r.preload));
                }
                Effect::Discard(id) => outstanding.retain(|(o, _)| o != id),
                _ => {}
            }
        }
    };
    outstanding.push((2, false));
    let effects = v.handle(decoded(2, (4000, 3000), (800, 600)));
    outstanding.retain(|&(o, _)| o != 2);
    track(&effects, &mut outstanding);
    for i in 0..10 {
        let effects = cmd(&mut v, Command::Next);
        track(&effects, &mut outstanding);
        // Now and then the current image arrives mid-hold.
        if i % 3 == 2
            && let Some(&(id, _)) = outstanding.iter().find(|(_, p)| !p)
        {
            outstanding.retain(|&(o, _)| o != id);
            let effects = v.handle(decoded(id, (4000, 3000), (800, 600)));
            track(&effects, &mut outstanding);
        }
        let preloads = outstanding.iter().filter(|(_, p)| *p).count();
        assert!(preloads <= 1, "{outstanding:?}");
        assert!(outstanding.len() - preloads <= 1, "{outstanding:?}");
    }
    assert_eq!(v.current(), Some(file("10.jpg").as_path()));
    // Preloading went on while the key was held.
    assert!(preloads_sent > 1);
}

#[test]
fn preload_reset_on_open() {
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    let effects = v.handle(Event::Open(file("b.jpg")));
    assert!(effects.contains(&Effect::Discard(2)));
    assert_eq!(current_decodes(&effects)[0].path, file("b.jpg"));
    // A dropped folder and an empty one let it go too.
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    v.handle(Event::OpenFolder(PathBuf::from("/e")));
    let effects = v.handle(Event::FolderScanned {
        folder: PathBuf::from("/e"),
        files: vec![Path::new("/e").join("x.jpg")],
    });
    assert!(effects.contains(&Effect::Discard(2)));
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    v.handle(Event::OpenFolder(PathBuf::from("/e")));
    let effects = v.handle(Event::FolderScanned {
        folder: PathBuf::from("/e"),
        files: Vec::new(),
    });
    assert!(effects.contains(&Effect::Discard(2)));
    // A rescan without the preloaded file preloads the new neighbour instead.
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    let effects = v.handle(scanned(&["a.jpg", "c.jpg"]));
    assert!(effects.contains(&Effect::Discard(2)));
    assert_eq!(preload(&effects).unwrap().path, file("c.jpg"));
}

/// `a.jpg` shown at 1000 × 600 with `b.jpg` preloaded (id 2).
fn released_setup() -> Viewer {
    browsing(&["a.jpg", "b.jpg"])
}

#[test]
fn minimize_releases() {
    let mut v = released_setup();
    // The preload goes; the display-size image (id 1) stays.
    assert_eq!(
        v.handle(Event::Minimized(true)),
        [Effect::Discard(2), Effect::ReleaseMemory]
    );
    assert_eq!(v.frame().image.unwrap().id, 1);
    // A preload finishing while minimized is dropped, and nothing new is preloaded.
    assert_eq!(
        v.handle(decoded(2, (4000, 3000), (800, 600))),
        [Effect::Discard(2)]
    );
    // A repeated minimize notice changes nothing.
    assert_eq!(v.handle(Event::Minimized(true)), []);
    // Restored, the preload resumes.
    let effects = v.handle(Event::Minimized(false));
    assert_eq!(preload(&effects).unwrap().path, file("b.jpg"));
    assert_eq!(current_decodes(&effects), NO_DECODES);
    assert!(!effects.contains(&Effect::ReleaseMemory));
}

#[test]
fn restore_rerequests_full_only_if_zoomed() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    // At fit, restoring needs nothing more.
    v.handle(Event::Minimized(true));
    assert_eq!(decodes(&v.handle(Event::Minimized(false))), NO_DECODES);
    // Zoomed in, the full-detail image goes while minimized and comes back on restore.
    let full = decodes(&cmd(&mut v, Command::ZoomIn))[0].id;
    v.handle(decoded(full, (4000, 3000), (4000, 3000)));
    assert_eq!(v.frame().image.unwrap().id, full);
    assert_eq!(
        v.handle(Event::Minimized(true)),
        [Effect::Discard(full), Effect::ReleaseMemory]
    );
    assert_eq!(v.frame().image.unwrap().id, 1);
    assert_eq!(
        decodes(&v.handle(Event::Minimized(false))),
        [&DecodeRequest {
            id: full + 1,
            path: file("a.jpg"),
            max: None,
            preload: false,
        }]
    );
    // A full-detail decode still running when minimized is dropped too.
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    let full = decodes(&cmd(&mut v, Command::ZoomIn))[0].id;
    assert_eq!(
        v.handle(Event::Minimized(true)),
        [Effect::Discard(full), Effect::ReleaseMemory]
    );
    assert_eq!(decodes(&v.handle(Event::Minimized(false)))[0].max, None);
}

/// Asserts `r` starts on whole pixels.
fn on_whole_pixels(r: Rect) {
    assert!(r.x.fract() == 0.0 && r.y.fract() == 0.0, "{r:?}");
}

/// A 4032 × 3024 photo at fit in a `w` × 1366 viewport, decoded at 1821 × 1366.
fn photo_at_fit(w: f32) -> Viewer {
    let mut v = opened(w, 1366.0);
    v.handle(decoded(1, (4032, 3024), (1821, 1366)));
    v
}

#[test]
fn fit_draws_display_decode_one_to_one() {
    let r = dest(&photo_at_fit(2578.0).frame());
    assert_eq!((r.w, r.h), (1821.0, 1366.0));
    on_whole_pixels(r);
}

#[test]
fn fit_is_one_to_one_at_odd_and_even_viewports() {
    for w in [2577.0, 2578.0] {
        let r = dest(&photo_at_fit(w).frame());
        assert_eq!((r.w, r.h), (1821.0, 1366.0), "viewport {w}");
        on_whole_pixels(r);
    }
}

#[test]
fn small_image_at_fit_lands_on_whole_pixels() {
    let mut v = opened(200.0, 100.0);
    v.handle(decoded(1, (101, 51), (101, 51)));
    let r = dest(&v.frame());
    assert_eq!((r.w, r.h), (101.0, 51.0));
    on_whole_pixels(r);
}

#[test]
fn actual_size_lands_on_whole_pixels() {
    // The viewport center is at 500.5 × 300.5, so the unsnapped edges are halves.
    let mut v = opened(1001.0, 601.0);
    v.handle(decoded(1, (4000, 3000), (801, 601)));
    v.handle(Event::Command(Command::ActualSize));
    let r = dest(&v.frame());
    assert_eq!((r.w, r.h), (4000.0, 3000.0));
    on_whole_pixels(r);
}

#[test]
fn turned_fit_is_one_to_one() {
    // A portrait photo turned to landscape asks for a decode fitting 1366 × 2578.
    let mut v = opened(2578.0, 1366.0);
    v.handle(decoded(1, (3024, 4032), (1025, 1366)));
    let id = decodes(&cmd(&mut v, Command::RotateRight))[0].id;
    v.handle(decoded(id, (3024, 4032), (1366, 1821)));
    let r = dest(&v.frame());
    assert_eq!((r.w, r.h), (1821.0, 1366.0));
    on_whole_pixels(r);
}

#[test]
fn wheel_zoom_does_not_drift() {
    let mut v = opened(1000.0, 600.0);
    v.handle(decoded(1, (4000, 3000), (800, 600)));
    let at = Point { x: 317.0, y: 211.0 };
    v.handle(Event::Wheel { notches: 1.0, at });
    let start = dest(&v.frame());
    for i in 0..20 {
        let notches = if i % 2 == 0 { 1.0 } else { -1.0 };
        v.handle(Event::Wheel { notches, at });
    }
    assert_eq!(dest(&v.frame()), start);
}

fn frame_shown(id: RequestId, has_alpha: bool) -> Event {
    Event::FrameShown { id, has_alpha }
}

#[test]
fn animated_decode_needs_nothing_more() {
    let mut v = opened(800.0, 600.0);
    assert_eq!(
        v.handle(animated(1, (100, 50), (100, 50))),
        [Effect::Redraw]
    );
}

#[test]
fn frame_updates_alpha() {
    let mut v = opened(800.0, 600.0);
    v.handle(animated(1, (100, 50), (100, 50)));
    assert!(!v.frame().image.unwrap().checkerboard);
    assert_eq!(v.handle(frame_shown(1, true)), [Effect::Redraw]);
    assert!(v.frame().image.unwrap().checkerboard);
}

#[test]
fn stale_frame_is_dropped() {
    let mut v = opened(800.0, 600.0);
    v.handle(animated(1, (100, 50), (100, 50)));
    assert_eq!(v.handle(frame_shown(99, true)), []);
    assert!(!v.frame().image.unwrap().checkerboard);
}

#[test]
fn stepping_stops_playback() {
    let mut v = opened(800.0, 600.0);
    v.handle(scanned(&["a.gif", "a.jpg", "b.jpg"]));
    v.handle(animated(1, (100, 50), (100, 50)));
    // It stays on screen without moving, then goes.
    let effects = cmd(&mut v, Command::Next);
    assert!(effects.contains(&Effect::SetPlaying(false)));
    assert_eq!(v.handle(frame_shown(1, true)), []);
    let effects = v.handle(decoded(2, (4000, 3000), (800, 600)));
    assert!(effects.contains(&Effect::Discard(1)));
}

#[test]
fn minimize_pauses_and_restore_resumes() {
    let mut v = opened(800.0, 600.0);
    v.handle(animated(1, (100, 50), (100, 50)));
    assert_eq!(
        v.handle(Event::Minimized(true)),
        [Effect::SetPlaying(false), Effect::ReleaseMemory]
    );
    assert_eq!(v.handle(Event::Minimized(true)), []);
    assert_eq!(
        v.handle(Event::Minimized(false)),
        [Effect::SetPlaying(true)]
    );
    assert_eq!(v.handle(Event::Minimized(false)), []);
}

#[test]
fn decode_finishing_while_minimized_starts_paused() {
    let mut v = opened(800.0, 600.0);
    v.handle(Event::Minimized(true));
    assert_eq!(
        v.handle(animated(1, (100, 50), (100, 50))),
        [Effect::SetPlaying(false), Effect::Redraw]
    );
}

#[test]
fn capped_animation_never_redecodes() {
    let mut v = opened(800.0, 600.0);
    v.handle(animated(1, (40000, 100), (16384, 41)));
    assert_eq!(decodes(&v.handle(resized(30000.0, 600.0))), NO_DECODES);
    assert_eq!(decodes(&cmd(&mut v, Command::ActualSize)), NO_DECODES);
    assert_eq!(decodes(&cmd(&mut v, Command::RotateRight)), NO_DECODES);
}

#[test]
fn preloaded_animation_plays_once_shown() {
    let mut v = browsing(&["a.jpg", "b.gif", "c.jpg"]);
    // Its arrival changes nothing on screen: the shell holds it on its first frame.
    assert_eq!(v.handle(animated(2, (100, 50), (100, 50))), []);
    let effects = cmd(&mut v, Command::Next);
    assert!(effects.contains(&Effect::Play(2)), "{effects:?}");
    assert_eq!(v.frame().image.unwrap().id, 2);
    // Frames of the shown animation now count.
    assert_eq!(v.handle(frame_shown(2, true)), [Effect::Redraw]);
}

#[test]
fn inflight_preloaded_animation_plays_on_arrival() {
    let mut v = browsing(&["a.jpg", "b.gif", "c.jpg"]);
    assert!(!cmd(&mut v, Command::Next).contains(&Effect::Play(2)));
    let effects = v.handle(animated(2, (100, 50), (100, 50)));
    assert!(effects.contains(&Effect::Play(2)), "{effects:?}");
    assert!(effects.contains(&Effect::Redraw));
    // The next one is preloaded.
    assert_eq!(preload(&effects).unwrap().path, file("c.jpg"));
}

#[test]
fn preloaded_animation_arriving_while_minimized_starts_paused() {
    let mut v = browsing(&["a.jpg", "b.gif"]);
    cmd(&mut v, Command::Next);
    v.handle(Event::Minimized(true));
    assert_eq!(
        v.handle(animated(2, (100, 50), (100, 50))),
        [
            Effect::Discard(1),
            Effect::Play(2),
            Effect::SetPlaying(false),
            Effect::Redraw
        ]
    );
}

#[test]
fn opened_animation_needs_no_play() {
    // Only a preload waits for `Play`; a decode for the current file plays on arrival.
    let mut v = browsing(&["a.jpg", "b.jpg"]);
    cmd(&mut v, Command::Next);
    v.handle(decoded(2, (4000, 3000), (800, 600)));
    let effects = cmd(&mut v, Command::Previous);
    let id = decodes(&effects)[0].id;
    assert!(
        !v.handle(animated(id, (100, 50), (100, 50)))
            .contains(&Effect::Play(id))
    );
    let mut v = opened(800.0, 600.0);
    assert!(
        !v.handle(animated(1, (100, 50), (100, 50)))
            .contains(&Effect::Play(1))
    );
}
