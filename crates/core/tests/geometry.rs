use lightimage_core::geometry::{
    MAX_SCALE, MIN_SCALE_FLOOR, PixelSize, Point, Rect, Rotation, Size, View, Zoom, decode_bound,
    fit_scale, fit_within, snap,
};

const IMG: PixelSize = PixelSize { w: 4000, h: 3000 };
const VP: Size = Size {
    w: 1000.0,
    h: 600.0,
};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Image-space point under a viewport point.
fn image_point_at(v: &View, p: Point) -> Point {
    let r = v.image_rect(IMG, VP);
    let s = v.scale(IMG, VP);
    Point {
        x: (p.x - r.x) / s,
        y: (p.y - r.y) / s,
    }
}

#[test]
fn fit_scale_letterboxes() {
    assert_eq!(fit_scale(IMG, VP, Rotation::R0), 0.2);
}

#[test]
fn fit_scale_uses_rotated_axes() {
    assert_eq!(fit_scale(IMG, VP, Rotation::R90), 0.15);
}

#[test]
fn fit_never_upscales() {
    assert_eq!(
        fit_scale(PixelSize { w: 200, h: 100 }, VP, Rotation::R0),
        1.0
    );
}

#[test]
fn fit_rect_is_centered() {
    assert_eq!(
        View::new().image_rect(IMG, VP),
        Rect {
            x: 100.0,
            y: 0.0,
            w: 800.0,
            h: 600.0
        }
    );
}

#[test]
fn zoom_at_keeps_anchor_fixed() {
    let anchor = Point { x: 300.0, y: 200.0 };
    let mut v = View::new();
    let before = image_point_at(&v, anchor);
    v.zoom_at(2.0, anchor, IMG, VP);
    let after = image_point_at(&v, anchor);
    assert!(near(before.x, after.x) && near(before.y, after.y));
    assert!(near(v.scale(IMG, VP), 0.4));
}

#[test]
fn zoom_clamps_to_max() {
    let mut v = View::new();
    for _ in 0..10 {
        v.zoom_at(10.0, Point { x: 500.0, y: 300.0 }, IMG, VP);
    }
    assert_eq!(v.scale(IMG, VP), MAX_SCALE);
}

#[test]
fn zoom_clamps_to_min() {
    let mut v = View::new();
    for _ in 0..10 {
        v.zoom_at(0.1, Point { x: 500.0, y: 300.0 }, IMG, VP);
    }
    assert_eq!(v.scale(IMG, VP), MIN_SCALE_FLOOR);

    let small = PixelSize { w: 200, h: 100 };
    let mut v = View::new();
    for _ in 0..10 {
        v.zoom_at(0.1, Point { x: 500.0, y: 300.0 }, small, VP);
    }
    assert_eq!(v.scale(small, VP), MIN_SCALE_FLOOR);
}

#[test]
fn pan_is_clamped_when_larger() {
    let mut v = View::new();
    v.zoom = Zoom::Scale(1.0);
    v.pan_by(Point { x: -1e6, y: 0.0 }, IMG, VP);
    let r = v.image_rect(IMG, VP);
    assert_eq!(r.x + r.w, 1000.0);
}

#[test]
fn pan_ignored_when_smaller() {
    let mut v = View::new();
    let before = v.image_rect(IMG, VP);
    v.pan_by(Point { x: 50.0, y: 50.0 }, IMG, VP);
    assert_eq!(v.image_rect(IMG, VP), before);
}

#[test]
fn toggle_fit_actual() {
    let anchor = Point { x: 300.0, y: 200.0 };
    let mut v = View::new();
    let before = image_point_at(&v, anchor);
    v.toggle_fit_actual(anchor, IMG, VP);
    assert_eq!(v.scale(IMG, VP), 1.0);
    let after = image_point_at(&v, anchor);
    assert!(near(before.x, after.x) && near(before.y, after.y));
    v.toggle_fit_actual(anchor, IMG, VP);
    assert_eq!(v.zoom, Zoom::Fit);
}

#[test]
fn set_actual_size_is_exactly_one() {
    let mut v = View::new();
    v.zoom = Zoom::Scale(0.3333);
    v.set_actual_size(Point { x: 500.0, y: 300.0 }, IMG, VP);
    assert_eq!(v.zoom, Zoom::Scale(1.0));
    assert_eq!(v.zoom_label(), "100%");
}

#[test]
fn zoom_label_values() {
    let mut v = View::new();
    assert_eq!(v.zoom_label(), "Fit");
    v.zoom = Zoom::Scale(1.0);
    assert_eq!(v.zoom_label(), "100%");
    v.zoom = Zoom::Scale(0.333);
    assert_eq!(v.zoom_label(), "33%");
}

#[test]
fn zero_viewport_is_safe() {
    let z = Size { w: 0.0, h: 0.0 };
    let f = fit_scale(IMG, z, Rotation::R0);
    assert!(f.is_finite() && f > 0.0);
    assert_eq!(f, MIN_SCALE_FLOOR);
    let r = View::new().image_rect(IMG, z);
    assert!(![r.x, r.y, r.w, r.h].iter().any(|n| n.is_nan()));
}

#[test]
fn rotation_cycles() {
    assert_eq!(Rotation::R0.cw().cw().cw().cw(), Rotation::R0);
    assert_eq!(Rotation::R0.ccw(), Rotation::R270);
    assert!(Rotation::R90.swaps_axes());
}

#[test]
fn fit_within_moved() {
    let size = |w, h| PixelSize { w, h };
    assert_eq!(
        fit_within(size(4000, 3000), size(1000, 1000)),
        size(1000, 750)
    );
    assert_eq!(
        fit_within(size(3000, 4000), size(1000, 1000)),
        size(750, 1000)
    );
    assert_eq!(fit_within(size(200, 100), size(1000, 1000)), size(200, 100));
    assert_eq!(
        fit_within(size(3000, 2000), size(1024, 1024)),
        size(1024, 683)
    );
    assert_eq!(fit_within(size(1, 10_000), size(100, 100)), size(1, 100));
    assert_eq!(
        fit_within(size(100_000, 1), size(1000, 1000)),
        size(1000, 1)
    );
}

#[test]
fn decode_bound_clamps_to_max_texture() {
    let size = |w, h| PixelSize { w, h };
    assert_eq!(decode_bound(None, 4096), size(4096, 4096));
    assert_eq!(decode_bound(Some(size(1000, 800)), 4096), size(1000, 800));
    assert_eq!(decode_bound(Some(size(9000, 800)), 4096), size(4096, 800));
}

#[test]
fn snap_takes_the_turned_drawn_size_when_within_a_pixel() {
    let r = Rect {
        x: 378.3,
        y: 0.0,
        w: 1366.0,
        h: 1821.4,
    };
    assert_eq!(
        snap(r, PixelSize { w: 1821, h: 1366 }, Rotation::R90),
        Rect {
            x: 378.0,
            y: 0.0,
            w: 1366.0,
            h: 1821.0
        }
    );
}

#[test]
fn snap_keeps_a_size_further_than_a_pixel() {
    let r = Rect {
        x: -700.4,
        y: 10.5,
        w: 4000.0,
        h: 3000.0,
    };
    assert_eq!(
        snap(r, PixelSize { w: 800, h: 600 }, Rotation::R0),
        Rect {
            x: -700.0,
            y: 11.0,
            w: 4000.0,
            h: 3000.0
        }
    );
}
