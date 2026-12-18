mod common;

use std::time::Duration;

use common::{MAX_TEXTURE, size};
use gif::{DisposalMethod, Encoder, Frame};
use lightimage_core::event::DecodeError;
use lightimage_core::format::Format;
use lightimage_core::geometry::PixelSize;
use lightimage_formats::pixels::CpuImage;
use lightimage_formats::{Decoded, decode, gif::canvas_size, info};

/// Black, red, green, blue.
const PALETTE: [u8; 12] = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
const K: u8 = 0;
const R: u8 = 1;
const G: u8 = 2;
const B: u8 = 3;

/// A `w` × `h` frame of `indexes` at (`x`, `y`).
fn frame(x: u16, y: u16, w: u16, h: u16, indexes: &[u8]) -> Frame<'static> {
    Frame {
        left: x,
        top: y,
        width: w,
        height: h,
        delay: 5,
        buffer: indexes.to_vec().into(),
        ..Frame::default()
    }
}

/// A 4 × 2 frame of one color.
fn solid(index: u8) -> Frame<'static> {
    frame(0, 0, 4, 2, &[index; 8])
}

fn gif_of(w: u16, h: u16, frames: &[Frame<'static>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, w, h, &PALETTE).unwrap();
    for frame in frames {
        encoder.write_frame(frame).unwrap();
    }
    drop(encoder);
    out
}

/// A GIF with a 4 × 2 screen.
fn gif(frames: &[Frame<'static>]) -> Vec<u8> {
    gif_of(4, 2, frames)
}

fn opened(bytes: &[u8], max: Option<PixelSize>) -> Decoded {
    decode(Format::Gif, bytes, max, MAX_TEXTURE).unwrap()
}

/// One letter per pixel, rows split by `/`; `.` is transparent.
fn text(image: &CpuImage) -> String {
    let rows: Vec<String> = (0..image.size.h)
        .map(|y| {
            (0..image.size.w)
                .map(|x| match image.pixel(x, y) {
                    [0, 0, 0, 0] => '.',
                    [0, 0, 0, 255] => 'K',
                    [0, 0, 255, 255] => 'R',
                    [0, 255, 0, 255] => 'G',
                    [255, 0, 0, 255] => 'B',
                    other => panic!("{other:?}"),
                })
                .collect()
        })
        .collect();
    rows.join("/")
}

/// Every canvas of one loop.
fn canvases(bytes: &[u8]) -> Vec<String> {
    let opened = opened(bytes, None);
    let mut out = vec![text(&opened.pixels)];
    let (mut animation, _) = opened.animation.expect("an animation");
    while let Some(frame) = animation.next_frame().unwrap() {
        out.push(text(&frame.pixels));
    }
    out
}

fn is_corrupt(bytes: &[u8]) -> bool {
    matches!(
        decode(Format::Gif, bytes, None, MAX_TEXTURE),
        Err(DecodeError::Corrupt { .. })
    )
}

#[test]
fn a_partial_frame_draws_over_the_one_before() {
    let bytes = gif(&[solid(R), frame(1, 1, 2, 1, &[G, B])]);
    assert_eq!(canvases(&bytes), ["RRRR/RRRR", "RRRR/RGBR"]);
}

#[test]
fn frames_are_clipped_to_the_canvas() {
    let overhang = frame(3, 1, 2, 2, &[G, B, B, B]);
    let outside = frame(9, 9, 2, 2, &[B; 4]);
    let bytes = gif(&[solid(R), overhang, outside]);
    assert_eq!(canvases(&bytes), ["RRRR/RRRR", "RRRR/RRRG", "RRRR/RRRG"]);
}

#[test]
fn disposal_of_the_frame_before() {
    for (dispose, third) in [
        (DisposalMethod::Any, "RGGR/RRRB"),
        (DisposalMethod::Keep, "RGGR/RRRB"),
        (DisposalMethod::Background, "R..R/RRRB"),
        (DisposalMethod::Previous, "RRRR/RRRB"),
    ] {
        let mut middle = frame(1, 0, 2, 1, &[G, G]);
        middle.dispose = dispose;
        let bytes = gif(&[solid(R), middle, frame(3, 1, 1, 1, &[B])]);
        assert_eq!(
            canvases(&bytes),
            ["RRRR/RRRR", "RGGR/RRRR", third],
            "{dispose:?}"
        );
    }
}

#[test]
fn undefined_disposal_keeps() {
    let mut middle = frame(1, 0, 2, 1, &[G, G]);
    middle.dispose = DisposalMethod::Previous;
    let mut bytes = gif(&[solid(R), middle, frame(3, 1, 1, 1, &[B])]);
    // The second graphic control extension's flags: disposal 3 becomes 5.
    let controls: Vec<usize> = (0..bytes.len() - 2)
        .filter(|&i| bytes[i..i + 3] == [0x21, 0xF9, 4])
        .collect();
    bytes[controls[1] + 3] = 5 << 2;
    assert_eq!(canvases(&bytes)[2], "RGGR/RRRB");
}

#[test]
fn background_disposal_of_a_clipped_frame() {
    let mut overhang = frame(3, 1, 2, 2, &[G; 4]);
    overhang.dispose = DisposalMethod::Background;
    let bytes = gif(&[solid(R), overhang, frame(0, 0, 1, 1, &[B])]);
    assert_eq!(canvases(&bytes)[2], "BRRR/RRR.");
}

#[test]
fn transparent_and_out_of_palette_indexes_show_what_is_below() {
    let mut see_through = frame(0, 0, 4, 1, &[G, K, G, K]);
    see_through.transparent = Some(K);
    let mut short = frame(0, 1, 4, 1, &[0, 1, 2, 3]);
    short.palette = Some(vec![0, 0, 255, 0, 255, 0]);
    let bytes = gif(&[solid(R), see_through, short]);
    assert_eq!(canvases(&bytes), ["RRRR/RRRR", "GRGR/RRRR", "GRGR/BGRR"]);
}

#[test]
fn interlaced_rows_are_put_in_place() {
    // Five rows come in the order 0, 4, 2, 1, 3.
    let mut first = frame(0, 0, 1, 5, &[K, R, G, B, R]);
    first.interlaced = true;
    let bytes = gif_of(1, 5, &[first]);
    assert_eq!(text(&opened(&bytes, None).pixels), "K/B/G/R/R");
}

#[test]
fn delays_are_hundredths_of_a_second() {
    let frames: Vec<_> = [0, 1, 2, 300]
        .map(|delay| Frame { delay, ..solid(R) })
        .into();
    let opened = opened(&gif(&frames), None);
    let (mut animation, first) = opened.animation.unwrap();
    let mut delays = vec![first];
    while let Some(frame) = animation.next_frame().unwrap() {
        delays.push(frame.delay);
    }
    assert_eq!(delays, [100, 100, 20, 3000].map(Duration::from_millis));
}

#[test]
fn every_loop_starts_from_a_clear_canvas() {
    let corner = frame(0, 0, 1, 1, &[R]);
    let bytes = gif(&[corner, frame(3, 1, 1, 1, &[B])]);
    let opened = opened(&bytes, None);
    let mut animation = opened.animation.unwrap().0;
    for _ in 0..3 {
        assert_eq!(
            text(&animation.next_frame().unwrap().unwrap().pixels),
            "R.../...B"
        );
        assert!(animation.next_frame().unwrap().is_none());
        animation.rewind();
        assert_eq!(
            text(&animation.next_frame().unwrap().unwrap().pixels),
            "R.../...."
        );
    }
}

#[test]
fn a_first_frame_larger_than_the_screen_sets_the_canvas() {
    let bytes = gif(&[frame(2, 1, 6, 1, &[R; 6]), frame(5, 0, 1, 1, &[B])]);
    assert_eq!(canvases(&bytes), ["RRRRRR", "RRRRRB"]);
    assert_eq!(canvas_size(&bytes), Some(size(6, 1)));
}

#[test]
fn a_smaller_first_frame_leaves_the_rest_transparent() {
    let bytes = gif(&[frame(3, 1, 1, 1, &[R])]);
    let opened = opened(&bytes, None);
    assert_eq!(text(&opened.pixels), "..../...R");
    assert!(opened.info.has_alpha);
    assert_eq!(
        info::read(Format::Gif, &bytes),
        (None, None, Some(size(4, 2)))
    );
}

#[test]
fn one_frame_is_a_still_shrunk_to_the_box() {
    let opened = opened(&gif(&[solid(R)]), Some(size(2, 2)));
    assert!(!opened.info.animated && opened.animation.is_none());
    assert_eq!(opened.info.full, size(4, 2));
    assert_eq!(text(&opened.pixels), "RR");
}

#[test]
fn an_animation_ignores_the_box() {
    let opened = opened(&gif(&[solid(R), solid(G)]), Some(size(2, 2)));
    assert!(opened.info.animated);
    assert_eq!(opened.info.decoded, size(4, 2));
}

#[test]
fn a_missing_trailer_still_plays() {
    let mut bytes = gif(&[solid(R), solid(G)]);
    assert_eq!(bytes.pop(), Some(0x3B));
    assert_eq!(canvases(&bytes), ["RRRR/RRRR", "GGGG/GGGG"]);
    let mut still = gif(&[solid(R)]);
    still.pop();
    assert!(!opened(&still, None).info.animated);
}

/// Where the last frame's descriptor starts.
fn last_descriptor(bytes: &[u8]) -> usize {
    (0..bytes.len() - 10)
        .rev()
        .find(|&i| bytes[i] == 0x2C && bytes[i + 5..i + 10] == [4, 0, 2, 0, 0])
        .unwrap()
}

/// `bytes` cut off inside the last frame's pixels.
fn cut(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.truncate(last_descriptor(&bytes) + 12);
    bytes
}

#[test]
fn a_damaged_second_frame_leaves_a_still() {
    let opened = opened(&cut(gif(&[solid(R), solid(G)])), Some(size(2, 2)));
    assert!(opened.animation.is_none());
    assert_eq!(text(&opened.pixels), "RR");
}

#[test]
fn a_damaged_third_frame_is_an_error_there() {
    let opened = opened(&cut(gif(&[solid(R), solid(G), solid(B)])), None);
    let mut animation = opened.animation.unwrap().0;
    assert_eq!(
        text(&animation.next_frame().unwrap().unwrap().pixels),
        "GGGG/GGGG"
    );
    assert!(animation.next_frame().is_err());
}

#[test]
fn a_frame_without_area_draws_nothing() {
    let mut bytes = gif(&[solid(R), solid(G), solid(B)]);
    let middle = (0..bytes.len() - 10)
        .filter(|&i| bytes[i] == 0x2C && bytes[i + 5..i + 10] == [4, 0, 2, 0, 0])
        .nth(1)
        .unwrap();
    bytes[middle + 5] = 0;
    bytes[middle + 7] = 0;
    assert_eq!(canvases(&bytes), ["RRRR/RRRR", "RRRR/RRRR", "BBBB/BBBB"]);
}

#[test]
fn unusable_files_are_corrupt() {
    let bytes = gif(&[solid(R)]);
    assert!(is_corrupt(&[]));
    assert!(is_corrupt(&bytes[..6]));
    assert!(is_corrupt(&bytes[..13]));
    // A screen of 65535 × 65535.
    let mut huge = bytes.clone();
    huge[6..10].fill(0xFF);
    assert!(is_corrupt(&huge));
    // Small enough for a texture, and still a gigabyte.
    huge[6..10].copy_from_slice(&[0, 64, 0, 64]);
    assert!(is_corrupt(&huge));
    assert_eq!(canvas_size(&[]), None);
}

#[test]
fn unknown_extensions_are_skipped() {
    let mut bytes = gif(&[solid(R), solid(G)]);
    let at = bytes.len() - 1;
    bytes.splice(at..at, [0x21, 0x77, 2, 1, 2, 0]);
    assert_eq!(canvases(&bytes), ["RRRR/RRRR", "GGGG/GGGG"]);
}

#[test]
fn a_cut_off_first_frame_is_corrupt() {
    let indexes: Vec<u8> = (0..32 * 32).map(|i| [R, G, B, K][i / 256]).collect();
    let bytes = gif_of(32, 32, &[frame(0, 0, 32, 32, &indexes)]);
    assert!(is_corrupt(&bytes[..bytes.len() - 12]));
}

#[test]
fn a_canvas_too_large_to_play_is_a_still() {
    let bytes = gif_of(
        8192,
        4104,
        &[frame(0, 0, 1, 1, &[R]), frame(1, 0, 1, 1, &[B])],
    );
    let opened = opened(&bytes, Some(size(100, 100)));
    assert!(!opened.info.animated && opened.animation.is_none());
    assert_eq!(opened.info.full, size(8192, 4104));
}
