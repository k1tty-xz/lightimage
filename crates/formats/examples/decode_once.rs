//! Decodes one file once, as the viewer's decode thread does, and prints the size it came out
//! at and the most memory the process had resident, in MB (Linux only, else 0).
//!
//! `scripts/bench.py` uses it for the peak memory of a decode, and to turn a HEIC into raw
//! pixels.
//!
//! `decode_once FILE [WIDTHxHEIGHT|full|none] [OUT.bgra]`: the box to fit, the full size, or
//! only reading the file, which is the memory a decode is compared with.

use lightimage_core::format::sniff;
use lightimage_core::geometry::PixelSize;
use lightimage_formats::decode;

/// The texture limit of a Direct3D 11 device, which caps every decode.
const MAX_TEXTURE: u32 = 16384;

fn main() {
    let mut args = std::env::args().skip(1);
    let usage = "usage: decode_once FILE [WIDTHxHEIGHT|full|none] [OUT.bgra]";
    let bytes = std::fs::read(args.next().expect(usage)).expect("read the file");
    let max = match args.next().as_deref() {
        None | Some("full") => None,
        Some("none") => return println!("0x0 {}", peak_memory()),
        Some(size) => {
            let (w, h) = size.split_once('x').expect(usage);
            Some(PixelSize {
                w: w.parse().expect(usage),
                h: h.parse().expect(usage),
            })
        }
    };
    let format = sniff(&bytes).expect("a known format");
    let decoded = decode(format, &bytes, max, MAX_TEXTURE).expect("decode");
    let PixelSize { w, h } = decoded.pixels.size;
    println!("{w}x{h} {}", peak_memory());
    if let Some(out) = args.next() {
        std::fs::write(out, &decoded.pixels.pbgra).expect("write the pixels");
    }
}

/// The high-water mark of this process's resident memory, in MB. Not `ru_maxrss`: that one
/// starts at the size of the process that started this one.
fn peak_memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let kib = line.and_then(|l| l.trim().strip_suffix(" kB")?.parse::<u64>().ok());
    kib.unwrap_or(0) / 1024
}
