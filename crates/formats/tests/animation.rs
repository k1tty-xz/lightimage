#![expect(clippy::cast_possible_truncation, reason = "test blobs are tiny")]

mod common;

use std::time::Duration;

use common::{MAX_TEXTURE, chunk, le24, size};
use image_webp::{ColorType, WebPEncoder};
use lightimage_core::event::DecodeError;
use lightimage_core::format::Format;
use lightimage_core::geometry::PixelSize;
use lightimage_formats::animation::{Animation, shown_delay};
use lightimage_formats::{Decoded, decode};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// One ANMF chunk: a `w` × `h` frame of `color` at `x`, for `ms`, without blending.
fn frame(color: [u8; 4], x: u32, (w, h): (u32, u32), ms: u32) -> Vec<u8> {
    let mut simple = Vec::new();
    WebPEncoder::new(&mut simple)
        .encode(&color.repeat((w * h) as usize), w, h, ColorType::Rgba8)
        .unwrap();
    let mut anmf = [le24(x / 2), le24(0), le24(w - 1), le24(h - 1), le24(ms)].concat();
    anmf.push(0x02);
    anmf.extend(&simple[12..]);
    chunk(*b"ANMF", &anmf)
}

/// An animated file of `frames`, followed by the chunks in `tail`.
fn webp(w: u32, h: u32, frames: &[Vec<u8>], tail: &[u8]) -> Vec<u8> {
    let exif = if tail.is_empty() { 0 } else { 0x08 };
    let mut vp8x = vec![0x12 | exif, 0, 0, 0];
    vp8x.extend([le24(w - 1), le24(h - 1)].concat());
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(*b"VP8X", &vp8x));
    body.extend(chunk(*b"ANIM", &[0; 6]));
    body.extend(frames.concat());
    body.extend(tail);
    [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
}

/// 4 × 2: all red for 50 ms, then the right half blue for 70 ms.
fn red_then_blue() -> Vec<Vec<u8>> {
    vec![frame(RED, 0, (4, 2), 50), frame(BLUE, 2, (2, 2), 70)]
}

fn opened(bytes: &[u8], max: Option<PixelSize>, max_texture: u32) -> Decoded {
    decode(Format::WebP, bytes, max, max_texture).unwrap()
}

fn playing(opened: Decoded) -> (Animation, Duration) {
    opened.animation.expect("an animation")
}

#[test]
fn delays_of_ten_ms_or_less_become_a_hundred() {
    for (file, shown) in [(0, 100), (10, 100), (11, 11), (70, 70)] {
        assert_eq!(shown_delay(file), ms(shown), "{file}");
    }
}

#[test]
fn an_animation_opens_at_full_size_whatever_the_box() {
    let opened = opened(
        &webp(4, 2, &red_then_blue(), &[]),
        Some(size(1, 1)),
        MAX_TEXTURE,
    );
    assert!(opened.info.animated);
    assert_eq!(opened.info.full, size(4, 2));
    assert_eq!(opened.info.decoded, size(4, 2));
    assert_eq!(opened.pixels.pixel(3, 0), [0, 0, 255, 255]);
    assert_eq!(playing(opened).1, ms(50));
}

#[test]
fn it_yields_every_frame_and_loops() {
    let first = opened(&webp(4, 2, &red_then_blue(), &[]), None, MAX_TEXTURE);
    let first_pixels = first.pixels.pbgra.clone();
    let (mut animation, _) = playing(first);
    for _ in 0..2 {
        let second = animation.next_frame().unwrap().unwrap();
        assert_eq!(second.delay, ms(70));
        assert_eq!(second.pixels.pixel(1, 0), [0, 0, 255, 255]);
        assert_eq!(second.pixels.pixel(3, 0), [255, 0, 0, 255]);
        assert!(animation.next_frame().unwrap().is_none());
        animation.rewind();
        let first = animation.next_frame().unwrap().unwrap();
        assert_eq!(first.pixels.pbgra, first_pixels);
        assert_eq!(first.delay, ms(50));
    }
}

#[test]
fn exif_orientation_turns_every_frame() {
    #[rustfmt::skip]
    let tiff = [
        b'M', b'M', 0, 42, 0, 0, 0, 8,
        0, 1,
        0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0,
        0, 0, 0, 0,
    ];
    let opened = opened(
        &webp(4, 2, &red_then_blue(), &chunk(*b"EXIF", &tiff)),
        None,
        MAX_TEXTURE,
    );
    assert_eq!(opened.info.full, size(2, 4));
    assert_eq!(opened.pixels.size, size(2, 4));
    let second = playing(opened).0.next_frame().unwrap().unwrap().pixels;
    assert_eq!(second.size, size(2, 4));
    // Turned 90 degrees clockwise: what was right is below.
    assert_eq!(second.pixel(0, 0), [0, 0, 255, 255]);
    assert_eq!(second.pixel(0, 3), [255, 0, 0, 255]);
}

#[test]
fn past_the_texture_limit_every_frame_is_shrunk() {
    let opened = opened(&webp(4, 2, &red_then_blue(), &[]), None, 2);
    assert_eq!(opened.info.full, size(4, 2));
    assert_eq!(opened.info.decoded, size(2, 1));
    let second = playing(opened).0.next_frame().unwrap().unwrap().pixels;
    assert_eq!(second.size, size(2, 1));
    assert_eq!(second.pixel(1, 0), [255, 0, 0, 255]);
}

#[test]
fn one_frame_is_a_still() {
    let opened = opened(
        &webp(4, 2, &red_then_blue()[..1], &[]),
        Some(size(2, 2)),
        MAX_TEXTURE,
    );
    assert!(!opened.info.animated && opened.animation.is_none());
    assert_eq!(opened.info.full, size(4, 2));
    assert_eq!(opened.pixels.size, size(2, 1));
}

#[test]
fn a_plain_still_opens_as_one() {
    let mut bytes = Vec::new();
    WebPEncoder::new(&mut bytes)
        .encode(&RED.repeat(8), 4, 2, ColorType::Rgba8)
        .unwrap();
    let opened = opened(&bytes, Some(size(2, 2)), MAX_TEXTURE);
    assert!(!opened.info.animated && opened.animation.is_none());
    assert_eq!(opened.pixels.size, size(2, 1));
}

#[test]
fn a_damaged_later_frame_is_an_error_there() {
    let mut frames = red_then_blue();
    frames[1][8 + 16 + 8 + 5..].fill(0xFF);
    let opened = opened(&webp(4, 2, &frames, &[]), None, MAX_TEXTURE);
    let result = playing(opened).0.next_frame();
    assert!(matches!(result, Err(DecodeError::Corrupt { .. })));
}

fn corrupt(bytes: &[u8]) -> bool {
    matches!(
        decode(Format::WebP, bytes, None, MAX_TEXTURE),
        Err(DecodeError::Corrupt { .. })
    )
}

#[test]
fn a_cut_off_animation_keeps_its_whole_frames() {
    let frames = [red_then_blue(), red_then_blue()].concat();
    let bytes = webp(4, 2, &frames, &[]);
    let opened = opened(&bytes[..bytes.len() - 6], None, MAX_TEXTURE);
    let mut animation = playing(opened).0;
    let mut more = 0;
    while animation.next_frame().unwrap().is_some() {
        more += 1;
    }
    assert_eq!(more, 2);
    // Not even one whole frame.
    let one = webp(4, 2, &frames[..1], &[]);
    assert!(corrupt(&one[..one.len() - 6]));
}

#[test]
fn a_wrong_riff_size_still_plays() {
    let mut bytes = webp(4, 2, &red_then_blue(), &[]);
    bytes[4] += 2;
    assert!(opened(&bytes, None, MAX_TEXTURE).info.animated);
}

#[test]
fn a_canvas_too_large_to_play_is_a_still() {
    let frames = [frame(RED, 0, (4, 2), 50), frame(BLUE, 2, (2, 2), 70)];
    let opened = opened(
        &webp(8192, 4104, &frames, &[]),
        Some(size(100, 100)),
        MAX_TEXTURE,
    );
    assert!(!opened.info.animated && opened.animation.is_none());
    assert_eq!(opened.info.full, size(8192, 4104));
}

#[test]
fn a_gigantic_canvas_is_corrupt() {
    assert!(corrupt(&webp(1 << 24, 255, &red_then_blue(), &[])));
}

/// The shapes that made image-webp panic (its issues #215 and #182): a frame whose own
/// size differs from its ANMF header's, with an alpha chunk before lossy data, and a
/// frame that reaches past the canvas.
#[test]
fn frames_that_contradict_their_headers_are_no_panic() {
    let mut mismatched = frame(RED, 0, (4, 2), 50);
    mismatched[8 + 6] = 9;
    let mut alpha = frame(RED, 0, (4, 2), 50);
    alpha[8 + 16..8 + 20].copy_from_slice(b"ALPH");
    let outside = frame(BLUE, 4, (4, 2), 50);
    for bad in [mismatched, alpha, outside] {
        let first = frame(RED, 0, (4, 2), 50);
        if let Ok(opened) = decode(
            Format::WebP,
            &webp(4, 2, &[first, bad.clone()], &[]),
            None,
            MAX_TEXTURE,
        ) && let Some((mut animation, _)) = opened.animation
        {
            while let Ok(Some(_)) = animation.next_frame() {}
        }
        _ = decode(Format::WebP, &webp(4, 2, &[bad], &[]), None, MAX_TEXTURE);
    }
}
