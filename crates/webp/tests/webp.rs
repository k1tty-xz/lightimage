#![expect(clippy::cast_possible_truncation, reason = "test blobs are tiny")]

use std::sync::Arc;

use image_webp::{ColorType, WebPEncoder};
use lightimage_webp::{AnimDecoder, decode_rgba, info};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn still(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let encoder = WebPEncoder::new(&mut out);
    encoder.encode(rgba, w, h, ColorType::Rgba8).unwrap();
    out
}

fn le24(v: u32) -> [u8; 3] {
    let [a, b, c, _] = v.to_le_bytes();
    [a, b, c]
}

fn chunk(fourcc: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = fourcc.to_vec();
    out.extend((payload.len() as u32).to_le_bytes());
    out.extend(payload);
    if payload.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// One ANMF chunk: a `w` × `h` frame of `color` at `x`, for `ms`, with `flags`.
fn frame(color: [u8; 4], x: u32, (w, h): (u32, u32), ms: u32, flags: u8) -> Vec<u8> {
    let simple = still(&color.repeat((w * h) as usize), w, h);
    let mut anmf = [le24(x / 2), le24(0), le24(w - 1), le24(h - 1), le24(ms)].concat();
    anmf.push(flags);
    // Without the RIFF header, the frame is the `VP8L` chunk.
    anmf.extend(&simple[12..]);
    chunk(*b"ANMF", &anmf)
}

fn animation(w: u32, h: u32, frames: &[Vec<u8>]) -> Vec<u8> {
    let mut vp8x = vec![0x12, 0, 0, 0];
    vp8x.extend([le24(w - 1), le24(h - 1)].concat());
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(*b"VP8X", &vp8x));
    body.extend(chunk(*b"ANIM", &[0; 6]));
    body.extend(frames.concat());
    [&b"RIFF"[..], &(body.len() as u32).to_le_bytes(), &body].concat()
}

/// 4 × 2: all red for 50 ms, then the right half blue for 70 ms.
fn red_then_blue() -> Vec<u8> {
    animation(
        4,
        2,
        &[
            frame(RED, 0, (4, 2), 50, 0x02),
            frame(BLUE, 2, (2, 2), 70, 0x02),
        ],
    )
}

fn anim(bytes: Vec<u8>) -> Result<AnimDecoder, lightimage_webp::Error> {
    AnimDecoder::new(Arc::from(bytes))
}

#[test]
fn still_round_trips() {
    let rgba = [1, 2, 3, 255, 4, 5, 6, 128];
    let bytes = still(&rgba, 2, 1);
    let info = info(&bytes).unwrap();
    assert_eq!((info.width, info.height, info.animated), (2, 1, false));
    assert_eq!(decode_rgba(&bytes).unwrap(), (2, 1, rgba.to_vec()));
}

#[test]
fn damaged_stills_are_errors() {
    let pixels: Vec<u8> = (0..64 * 64 * 4u32).map(|i| (i * 7 % 251) as u8).collect();
    let bytes = still(&pixels, 64, 64);
    for bad in [&[][..], &bytes[..10], &bytes[..bytes.len() / 2]] {
        assert!(decode_rgba(bad).is_err());
        assert!(anim(bad.to_vec()).is_err());
    }
    assert!(info(&[]).is_err());
    assert!(info(&bytes[..10]).is_err());
}

#[test]
fn animation_info() {
    let bytes = red_then_blue();
    let info = info(&bytes).unwrap();
    assert_eq!((info.width, info.height, info.animated), (4, 2, true));
    let decoder = anim(bytes).unwrap();
    assert_eq!(decoder.size(), (4, 2));
    assert!(decoder.has_next());
}

#[test]
fn frames_are_whole_canvases_and_reset_starts_over() {
    let mut decoder = anim(red_then_blue()).unwrap();
    let first = RED.repeat(8);
    let second = [RED, RED, BLUE, BLUE].concat().repeat(2);
    for _ in 0..2 {
        assert_eq!(decoder.next_frame().unwrap(), Some((&first[..], 50)));
        assert_eq!(decoder.next_frame().unwrap(), Some((&second[..], 120)));
        assert_eq!(decoder.next_frame().unwrap(), None);
        decoder.reset();
    }
}

#[test]
fn damaged_second_frame_is_an_error() {
    let mut bad = frame(BLUE, 2, (2, 2), 70, 0x02);
    // Past the ANMF header, the VP8L chunk header and the 5 bytes of its image header.
    bad[8 + 16 + 8 + 5..].fill(0xFF);
    let bytes = animation(4, 2, &[frame(RED, 0, (4, 2), 50, 0x02), bad]);
    let mut decoder = anim(bytes).unwrap();
    assert!(decoder.next_frame().unwrap().is_some());
    assert!(decoder.next_frame().is_err());
}

#[test]
fn truncated_animation_is_an_error() {
    let bytes = red_then_blue();
    let half = bytes.len() / 2;
    assert!(anim(bytes[..half].to_vec()).is_err());
}

#[test]
fn the_decoder_can_move_to_another_thread() {
    let mut decoder = anim(red_then_blue()).unwrap();
    std::thread::spawn(move || assert!(decoder.next_frame().unwrap().is_some()))
        .join()
        .unwrap();
}
