<div align="center">

<img src="crates/app/resources/lightimage.svg" width="112" height="112" alt="">

# lightimage

A fast, lightweight image viewer for Windows 11

[**Download**](https://github.com/k1tty-xz/lightimage/releases/latest) ·
[Features](#features) ·
[Shortcuts](#shortcuts) ·
[Building](#building)

<img src="assets/preview.png" width="800" alt="lightimage showing a 17th-century portrait of Madame de Maintenon, with the toolbar and the previous and next buttons">

</div>

## Features

- **Opens phone photos:** HEIC and AVIF work without installing codecs.
- **Small and native:** one program drawn with Direct2D, with no web view.
- **Sharp and true to color:** pixel for pixel at 100 %, with embedded color
  profiles applied.
- **Quick to browse:** the arrow keys move through the folder, and the next image
  is already loaded.
- **Out of the way:** the toolbar appears only when you move the mouse.
- **Safe:** it never changes your files. Rotation only affects the view.

**Formats:** JPEG, PNG, GIF, WebP, HEIC/HEIF, AVIF, BMP, TIFF and ICO. GIF and WebP
animations play; animated AVIFs and multi-page TIFFs show their first image.

## Install

1. Download `lightimage-setup.exe` from the
   [latest release](https://github.com/k1tty-xz/lightimage/releases/latest).
2. Run it. It installs for your user only and needs no admin rights.
3. Right-click an image and choose **Open with** → **lightimage**. Your default apps
   stay as they are.

To run it without installing, download `lightimage.exe` instead.

> [!NOTE]
> The program is not code-signed, so Windows SmartScreen may warn you. Choose
> **More info**, then **Run anyway**.

Requires Windows 11 22H2 or later, 64-bit.

## Shortcuts

| Key | Action |
| --- | --- |
| <kbd>←</kbd> <kbd>→</kbd> | Previous / next image |
| <kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>Ctrl</kbd>+<kbd>−</kbd> | Zoom in / out |
| Mouse wheel | Zoom at the pointer |
| Double-click | Switch between fit and 100 % |
| <kbd>F</kbd> / <kbd>1</kbd> | Fit / 100 % |
| <kbd>L</kbd> / <kbd>R</kbd> | Rotate left / right |
| <kbd>I</kbd> | Show image info |
| <kbd>F11</kbd> | Fullscreen |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open an image |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> | Copy the image |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>C</kbd> | Copy the file path |

## Building

On Windows, install [Rust](https://rustup.rs) with the MSVC build tools, then run:

```
cargo build --release
```

The program is written to `target\release\lightimage.exe`.

## History

lightimage was developed in a private repository. This one starts with the first
public version, which is why everything before it is a single commit.

## License

[MIT](LICENSE-MIT). The terms of the libraries it includes are in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
