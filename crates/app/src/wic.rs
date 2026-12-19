//! Decoding with the Windows Imaging Component, straight to display size.

use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr;

use lightimage_core::event::{DecodeError, DecodedInfo};
use lightimage_core::geometry::{PixelSize, decode_bound, fit_within};
use lightimage_core::orientation::Orientation;
use lightimage_formats::pixels::CpuImage;
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, HGLOBAL, WINCODEC_ERR_BADHEADER,
    WINCODEC_ERR_BADIMAGE, WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_STREAMREAD,
    WINCODEC_ERR_UNSUPPORTEDOPERATION,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory2, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppPBGRA, IWICBitmapFrameDecode, IWICBitmapSource, IWICColorContext,
    IWICImagingFactory, IWICPixelFormatInfo2, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone,
    WICBitmapEncoderNoCache, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeCustom, WICBitmapTransformFlipHorizontal, WICBitmapTransformFlipVertical,
    WICBitmapTransformOptions, WICBitmapTransformRotate0, WICBitmapTransformRotate90,
    WICBitmapTransformRotate180, WICBitmapTransformRotate270, WICColorContextExifColorSpace,
    WICColorContextProfile, WICDecodeMetadataCacheOnDemand,
    WICPixelFormatNumericRepresentationIndexed,
};
use windows::Win32::System::Com::StructuredStorage::{
    CreateStreamOnHGlobal, GetHGlobalFromStream, PROPVARIANT,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IStream, STATFLAG_NONAME, STATSTG,
};
use windows::Win32::System::Variant::{VT_LPSTR, VT_LPWSTR, VT_UI2};
use windows::core::{GUID, HRESULT, Interface, PCWSTR, w};

use crate::shell::Global;

/// `IWICColorContext`'s EXIF color space value for sRGB.
const EXIF_SRGB: u32 = 1;
/// `IWICColorContext`'s EXIF color space value for Adobe RGB.
const EXIF_ADOBE_RGB: u32 = 2;

/// Decodes the first frame of `path`, oriented by its EXIF orientation, at the largest
/// size that fits `max` and `max_texture` on each axis (only `max_texture` when `max`
/// is `None`) without upscaling, as 32bpp premultiplied BGRA.
///
/// COM must already be initialized on the calling thread.
///
/// # Errors
///
/// Returns why the file couldn't be decoded.
pub fn decode(
    path: &Path,
    max: Option<PixelSize>,
    max_texture: u32,
) -> Result<(CpuImage, DecodedInfo), DecodeError> {
    decode_wic(path, decode_bound(max, max_texture)).map_err(|e| decode_error(path, &e))
}

fn decode_wic(path: &Path, bound: PixelSize) -> windows::core::Result<(CpuImage, DecodedInfo)> {
    // SAFETY: plain COM calls on the caller's initialized COM thread. Every pointer
    // passed is to a live local, and `pbgra` is exactly `stride * h` bytes, which is
    // what CopyPixels writes for the whole `target.w` × `target.h` image.
    unsafe {
        let factory = factory()?;
        // Dropped in reverse order: the file after everything that reads from it.
        let (_file, frame) = open_frame(&factory, path)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&raw mut w, &raw mut h)?;
        let o = Orientation::from_exif(orientation(&frame));
        let full = o.oriented(PixelSize { w, h });
        let target = fit_within(full, bound);
        let frame_target = o.oriented(target);

        let format = frame.GetPixelFormat()?;
        let context = color_context(&factory, &frame)?;
        let scale = |source: &IWICBitmapSource| -> windows::core::Result<IWICBitmapSource> {
            let scaler = factory.CreateBitmapScaler()?;
            scaler.Initialize(
                source,
                frame_target.w,
                frame_target.h,
                WICBitmapInterpolationModeHighQualityCubic,
            )?;
            Ok(scaler.into())
        };
        let premultiply = |source: &IWICBitmapSource| -> windows::core::Result<IWICBitmapSource> {
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(
                source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            Ok(converter.into())
        };
        let frame: IWICBitmapSource = frame.into();
        let premultiplied = if may_be_transparent(&factory, format)? {
            // Premultiplied before scaling, so the scaler averages premultiplied pixels
            // and transparent ones lend no color to their neighbors.
            scale(&premultiply(&frame)?)?
        } else {
            // Right on the frame, the scaler uses the decoder's own scaled decode where
            // it has one (JPEG) and resamples only the rest.
            premultiply(&scale(&frame)?)?
        };
        let srgb = to_srgb(&factory, premultiplied, context.as_ref())?;
        let oriented = upright(&factory, srgb, o)?;
        let stride = target.w * 4;
        let mut pbgra = vec![0; stride as usize * target.h as usize];
        oriented.CopyPixels(ptr::null(), stride, &mut pbgra)?;

        let pixels = CpuImage::packed(target, pbgra);
        let info = DecodedInfo {
            full,
            decoded: target,
            has_alpha: pixels.has_alpha,
            animated: false,
        };
        Ok((pixels, info))
    }
}

/// `source` converted from the color space `context` to sRGB, or `source` itself when
/// `context` is `None` or the transform rejects the profile.
///
/// The transform comes after the scaler, so only display-size pixels are converted. It
/// runs on premultiplied pixels, which is exact for opaque ones.
fn to_srgb(
    factory: &IWICImagingFactory,
    source: IWICBitmapSource,
    context: Option<&IWICColorContext>,
) -> windows::core::Result<IWICBitmapSource> {
    let Some(context) = context else {
        return Ok(source);
    };
    // SAFETY: plain COM calls on the caller's COM thread.
    unsafe {
        let srgb = factory.CreateColorContext()?;
        srgb.InitializeFromExifColorSpace(EXIF_SRGB)?;
        let transform = factory.CreateColorTransformer()?;
        // A profile the transform rejects at `Initialize` keeps the coded colors, so the
        // file still opens. One it accepts but rejects when pixels are read fails the
        // decode (Windows reports it only at CopyPixels).
        match transform.Initialize(&source, context, &srgb, &GUID_WICPixelFormat32bppPBGRA) {
            Ok(()) => Ok(transform.into()),
            Err(_) => Ok(source),
        }
    }
}

/// `source` shown in orientation `o`. Upright pixels copy straight out; the flip rotator
/// reads pixel by pixel, so it needs a buffered source.
fn upright(
    factory: &IWICImagingFactory,
    source: IWICBitmapSource,
    o: Orientation,
) -> windows::core::Result<IWICBitmapSource> {
    if o == Orientation::Normal {
        return Ok(source);
    }
    // SAFETY: plain COM calls on the caller's COM thread.
    unsafe {
        let buffered = factory.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
        let rotator = factory.CreateBitmapFlipRotator()?;
        rotator.Initialize(&buffered, flip_rotate(o))?;
        Ok(rotator.into())
    }
}

/// A new WIC imaging factory; the caller must have initialized COM on this thread.
fn factory() -> windows::core::Result<IWICImagingFactory> {
    // SAFETY: a plain COM call on the caller's initialized COM thread.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory2, None, CLSCTX_INPROC_SERVER) }
}

/// `bgra`, the tightly packed straight-alpha BGRA rows of an image of `size`, encoded as
/// a PNG straight into global memory. COM must already be initialized on the calling
/// thread.
///
/// # Errors
///
/// Returns the WIC error if encoding fails; nothing is left allocated.
///
/// # Panics
///
/// If WIC breaks its contract: a frame on success, a stream that fits in memory.
pub fn encode_png(size: PixelSize, bgra: &[u8]) -> windows::core::Result<Global> {
    // SAFETY: plain COM calls on the caller's initialized COM thread. With
    // `fDeleteOnRelease` false the stream never frees its HGLOBAL, so `png` owns it
    // (its current handle, which growing may have moved) once the stream is released.
    unsafe {
        let stream = CreateStreamOnHGlobal(HGLOBAL::default(), false)?;
        let written = write_png(&stream, size, bgra);
        let mem = GetHGlobalFromStream(&stream);
        drop(stream);
        let mut png = Global::from_raw(mem?, 0);
        let len = written?;
        png.shrink_to(len)?;
        Ok(png)
    }
}

/// Encodes `bgra` as a PNG into `stream`, and returns its length.
fn write_png(stream: &IStream, size: PixelSize, bgra: &[u8]) -> windows::core::Result<usize> {
    let PixelSize { w, h } = size;
    // SAFETY: plain COM calls on the caller's initialized COM thread; every pointer
    // passed is to a live local. WritePixels reads `stride * h` bytes, all of `bgra`.
    unsafe {
        let factory = factory()?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, ptr::null())?;
        encoder.Initialize(stream, WICBitmapEncoderNoCache)?;
        let (mut frame, mut options) = (None, None);
        encoder.CreateNewFrame(&raw mut frame, &raw mut options)?;
        let frame = frame.expect("set when CreateNewFrame succeeds");
        frame.Initialize(options.as_ref())?;
        frame.SetSize(w, h)?;
        // A native PNG format, so the encoder keeps it.
        let mut format = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&raw mut format)?;
        frame.WritePixels(h, 4 * w, bgra)?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut stat = STATSTG::default();
        stream.Stat(&raw mut stat, STATFLAG_NONAME)?;
        Ok(usize::try_from(stat.cbSize).expect("a PNG in memory fits usize"))
    }
}

/// The date taken (EXIF form `YYYY:MM:DD HH:MM:SS`), the camera and the size of `path`'s
/// first frame with its EXIF orientation applied (as [`DecodedInfo::full`] has it), each
/// `None` when the file has none. COM must already be initialized on the calling thread.
///
/// The date is the EXIF `DateTimeOriginal` string, read from its place in the file
/// (`/app1/ifd/exif` in a JPEG, `/ifd/exif` in a TIFF); `System.Photo.DateTaken` is a
/// FILETIME that would need a time zone. The camera is the `System.Photo.CameraManufacturer`
/// and `System.Photo.CameraModel` strings, which any codec with EXIF-like metadata answers.
#[must_use]
pub fn read_info(path: &Path) -> (Option<String>, Option<String>, Option<PixelSize>) {
    let Ok((_file, frame)) = factory().and_then(|factory| open_frame(&factory, path)) else {
        return (None, None, None);
    };
    // The EXIF tag DateTimeOriginal is 0x9003 = 36867.
    let taken = string(&frame, w!("/app1/ifd/exif/{ushort=36867}"))
        .or_else(|| string(&frame, w!("/ifd/exif/{ushort=36867}")));
    let make = string(&frame, w!("System.Photo.CameraManufacturer"));
    let model = string(&frame, w!("System.Photo.CameraModel"));
    let (mut w, mut h) = (0, 0);
    // SAFETY: `w` and `h` are live locals for the call to fill in.
    let size = unsafe { frame.GetSize(&raw mut w, &raw mut h) }
        .ok()
        .map(|()| Orientation::from_exif(orientation(&frame)).oriented(PixelSize { w, h }));
    (
        taken,
        lightimage_formats::info::camera(make.as_deref(), model.as_deref()),
        size,
    )
}

/// The first frame of `path`, with the file it is read from, which must stay open for as
/// long as the frame is used. WIC itself would open no path over 260 characters.
fn open_frame(
    factory: &IWICImagingFactory,
    path: &Path,
) -> windows::core::Result<(File, IWICBitmapFrameDecode)> {
    let file = File::open(path)?;
    // SAFETY: plain COM calls on the caller's initialized COM thread. The handle is open,
    // and stays so while the decoder lives: the caller drops the frame first.
    let frame = unsafe {
        factory
            .CreateDecoderFromFileHandle(
                file.as_raw_handle() as usize,
                ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )?
            .GetFrame(0)?
    };
    Ok((file, frame))
}

/// The value at metadata query `name` of `frame`.
fn metadata(frame: &IWICBitmapFrameDecode, name: PCWSTR) -> windows::core::Result<PROPVARIANT> {
    let mut value = PROPVARIANT::default();
    // SAFETY: `value` is a live PROPVARIANT for the call to fill in; the windows crate's
    // PROPVARIANT clears itself (PropVariantClear) when dropped.
    unsafe {
        frame
            .GetMetadataQueryReader()?
            .GetMetadataByName(name, &raw mut value)?;
    }
    Ok(value)
}

/// The string at metadata query `name` of `frame`, if it has one. EXIF text comes back
/// as a `VT_LPSTR`.
fn string(frame: &IWICBitmapFrameDecode, name: PCWSTR) -> Option<String> {
    let value = metadata(frame, name).ok()?;
    // SAFETY: `vt` says which union field is set; a VT_LPSTR or VT_LPWSTR holds a valid
    // NUL-terminated string that lives as long as `value`.
    unsafe {
        let value = &value.Anonymous.Anonymous;
        // The camera policies are VT_LPWSTR; raw EXIF ASCII is VT_LPSTR, and may not be
        // UTF-8, in which case there is no string.
        if value.vt == VT_LPWSTR {
            value.Anonymous.pwszVal.to_string().ok()
        } else if value.vt == VT_LPSTR {
            value.Anonymous.pszVal.to_string().ok()
        } else {
            None
        }
    }
}

/// The frame's color space when it isn't sRGB: its embedded RGB ICC profile, or else
/// the EXIF Adobe RGB color space. A frame with neither is sRGB, and so is one whose
/// codec has no color contexts at all (BMP, GIF and ICO answer
/// `WINCODEC_ERR_UNSUPPORTEDOPERATION`). An embedded profile wins over EXIF; a non-RGB one
/// (gray, CMYK) doesn't describe the PBGRA pixels the converter hands over, so it isn't
/// applied, as for the bundled formats.
fn color_context(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
) -> windows::core::Result<Option<IWICColorContext>> {
    // SAFETY: plain COM calls on the caller's COM thread. The first GetColorContexts,
    // with a NULL array and cCount 0, only writes the count to a live local (the windows
    // crate's slice wrapper can't pass NULL, so it calls the vtable directly); the second
    // gets an array of exactly that many contexts, each created by the factory as the
    // docs require.
    let contexts = unsafe {
        let mut count = 0;
        match (Interface::vtable(frame).GetColorContexts)(
            frame.as_raw(),
            0,
            ptr::null_mut(),
            &raw mut count,
        )
        .ok()
        {
            Err(e) if e.code() == WINCODEC_ERR_UNSUPPORTEDOPERATION => return Ok(None),
            result => result?,
        }
        let mut contexts = (0..count)
            .map(|_| factory.CreateColorContext().map(Some))
            .collect::<windows::core::Result<Vec<_>>>()?;
        frame.GetColorContexts(&mut contexts, &raw mut count)?;
        contexts.into_iter().flatten().collect::<Vec<_>>()
    };
    let mut adobe_rgb = None;
    for context in contexts {
        // SAFETY: a plain COM call on a live context.
        let kind = unsafe { context.GetType()? };
        if kind == WICColorContextProfile {
            return Ok(is_rgb_profile(&context)?.then_some(context));
        }
        if kind == WICColorContextExifColorSpace {
            // SAFETY: a plain COM call on a live EXIF context, the only kind its docs
            // allow it on.
            if unsafe { context.GetExifColorSpace()? } == EXIF_ADOBE_RGB {
                adobe_rgb = Some(context);
            }
        }
    }
    Ok(adobe_rgb)
}

/// Whether a profile context's ICC header names the RGB color space (bytes 16..20).
fn is_rgb_profile(context: &IWICColorContext) -> windows::core::Result<bool> {
    let mut size = 0;
    // SAFETY: a NULL buffer asks only for the profile size, written to a live local; the
    // windows crate's slice wrapper can't pass NULL, so this calls the vtable directly.
    unsafe {
        (Interface::vtable(context).GetProfileBytes)(
            context.as_raw(),
            0,
            ptr::null_mut(),
            &raw mut size,
        )
        .ok()?;
    }
    let mut icc = vec![0; size as usize];
    // SAFETY: `icc` is exactly the size the call above reported.
    unsafe { context.GetProfileBytes(&mut icc, &raw mut size)? };
    Ok(icc.get(16..20) == Some(b"RGB "))
}

/// Whether pixels of `format` may be transparent: a format with an alpha channel, or an
/// indexed one, whose palette may hold transparent colors (`SupportsTransparency` is
/// false for every indexed format).
fn may_be_transparent(factory: &IWICImagingFactory, format: GUID) -> windows::core::Result<bool> {
    // SAFETY: plain COM calls on the caller's COM thread; a pixel format's GUID is its
    // component's CLSID.
    unsafe {
        let info: IWICPixelFormatInfo2 = factory.CreateComponentInfo(&raw const format)?.cast()?;
        Ok(info.SupportsTransparency()?.as_bool()
            || info.GetNumericRepresentation()? == WICPixelFormatNumericRepresentationIndexed)
    }
}

/// The frame's EXIF orientation tag, 1 (as stored) when it has none.
fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    let Ok(value) = metadata(frame, w!("System.Photo.Orientation")) else {
        return 1;
    };
    // SAFETY: `vt` says which union field is set.
    unsafe {
        let value = &value.Anonymous.Anonymous;
        if value.vt == VT_UI2 {
            value.Anonymous.uiVal
        } else {
            1
        }
    }
}

/// The flip and clockwise turn that show an image in orientation `o`.
/// The flip rotator flips first, then turns.
fn flip_rotate(o: Orientation) -> WICBitmapTransformOptions {
    let flip_then = |turn: WICBitmapTransformOptions| {
        WICBitmapTransformOptions(WICBitmapTransformFlipHorizontal.0 | turn.0)
    };
    match o {
        Orientation::Normal => WICBitmapTransformRotate0,
        Orientation::MirrorH => WICBitmapTransformFlipHorizontal,
        Orientation::Rotate180 => WICBitmapTransformRotate180,
        Orientation::MirrorV => WICBitmapTransformFlipVertical,
        Orientation::Transpose => flip_then(WICBitmapTransformRotate270),
        Orientation::Rotate90 => WICBitmapTransformRotate90,
        Orientation::Transverse => flip_then(WICBitmapTransformRotate90),
        Orientation::Rotate270 => WICBitmapTransformRotate270,
    }
}

fn decode_error(path: &Path, e: &windows::core::Error) -> DecodeError {
    const FILE_NOT_FOUND: HRESULT = HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0);
    const PATH_NOT_FOUND: HRESULT = HRESULT::from_win32(ERROR_PATH_NOT_FOUND.0);
    match e.code() {
        FILE_NOT_FOUND | PATH_NOT_FOUND => DecodeError::NotFound,
        WINCODEC_ERR_COMPONENTNOTFOUND => DecodeError::Unsupported {
            ext: path
                .extension()
                .map_or_default(|ext| ext.to_string_lossy().to_lowercase()),
        },
        WINCODEC_ERR_BADHEADER | WINCODEC_ERR_BADIMAGE | WINCODEC_ERR_STREAMREAD => {
            DecodeError::Corrupt {
                detail: e.to_string(),
            }
        }
        _ => DecodeError::Other {
            detail: e.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_flip_then_turn() {
        assert_eq!(flip_rotate(Orientation::Normal), WICBitmapTransformRotate0);
        assert_eq!(
            flip_rotate(Orientation::Rotate90),
            WICBitmapTransformRotate90
        );
        assert_eq!(flip_rotate(Orientation::Transpose).0, 8 | 3);
        assert_eq!(flip_rotate(Orientation::Transverse).0, 8 | 1);
    }
}
