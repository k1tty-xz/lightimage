# Test fixture sources

Every committed file's license was read at its source. Wording is quoted exactly.
Files whose license does not clearly allow redistribution are never committed;
`scripts/fetch-fixtures.sh` downloads them into `downloaded/` (gitignored).

## libavif (BSD-2-Clause)

Repository: https://github.com/AOMediaCodec/libavif, directory `tests/data`.
`LICENSE` starts:

> Copyright 2019 Joe Drago. All rights reserved.
>
> Redistribution and use in source and binary forms, with or without
> modification, are permitted provided that the following conditions are met:
>
> 1. Redistributions of source code must retain the above copyright notice, this
> list of conditions and the following disclaimer.
>
> 2. Redistributions in binary form must reproduce the above copyright notice,
> this list of conditions and the following disclaimer in the documentation
> and/or other materials provided with the distribution.

`tests/data/README.md` says, for each file below except the cosmos one:
"License: [same as libavif](https://github.com/AOMediaCodec/libavif/blob/main/LICENSE)".

| Path | Source URL | Features |
|---|---|---|
| `avif/abc_color_irot_alpha_irot.avif` | https://github.com/AOMediaCodec/libavif/blob/main/tests/data/abc_color_irot_alpha_irot.avif | `irot` on color and alpha, 8-bit |
| `avif/sofa_grid1x5_420.avif` | https://github.com/AOMediaCodec/libavif/blob/main/tests/data/sofa_grid1x5_420.avif | grid 1x5 of 4:2:0 tiles |
| `avif/paris_icc_exif_xmp.avif` | https://github.com/AOMediaCodec/libavif/blob/main/tests/data/paris_icc_exif_xmp.avif | embedded ICC, Exif, XMP |
| `jpeg/paris_exif_xmp_icc.jpg` | https://github.com/AOMediaCodec/libavif/blob/main/tests/data/paris_exif_xmp_icc.jpg | JPEG with ICC, Exif, XMP |

### `downloaded/colors-animated-8bpc.avif`

Fetched, not committed. Source: https://github.com/AOMediaCodec/libavif/blob/main/tests/data/colors-animated-8bpc.avif
(1235 bytes, an animated AVIF sequence). License: same as libavif (BSD-2-Clause, above).

### `avif/cosmos1650_yuv444_10bpc_p3pq.avif`

Source: https://github.com/AOMediaCodec/libavif/blob/main/tests/data/io/cosmos1650_yuv444_10bpc_p3pq.avif.
10-bit 4:4:4, P3 primaries, PQ transfer. README says:

> License: [Creative Commons Attribution license (reuse allowed)](https://creativecommons.org/licenses/by/3.0/legalcode)
>
> Source: ["Cosmos Laundromat" movie](https://www.youtube.com/watch?v=Y-rmzh0PI3c) (frame at around 1 minute past the beginning)

Attribution: frame from "Cosmos Laundromat", (c) Blender Foundation, https://www.blender.org, CC BY 3.0.

## johncf/apple-hdr-heic (MIT)

Repository: https://github.com/johncf/apple-hdr-heic. `LICENSE`:

> MIT License
>
> Copyright (c) 2024 John Charankattu
>
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.

| Path | Source URL | Features |
|---|---|---|
| `heic/iphone_hdr.heic` | https://github.com/johncf/apple-hdr-heic/blob/master/tests/data/hdr-sample.heic (stored in Git LFS; fetched via media.githubusercontent.com) | iPhone HDR photo with gain map |

## libheif (MIT)

`examples/COPYING` in https://github.com/strukturag/libheif reads:

> MIT License
>
> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all
> copies or substantial portions of the Software.

It names no copyright holder and does not mention `example.heic` explicitly; it is the
license of the `examples/` directory that contains the file.

| Path | Source URL | Features |
|---|---|---|
| `heic/libheif_example.heic` | https://github.com/strukturag/libheif/blob/master/examples/example.heic | HEVC, `mif1` brand |

## Downloaded, never committed

From https://heic.digital/download-sample/<name>; no license permitting redistribution was found, so
these are fetched at test time by `scripts/fetch-fixtures.sh` and checked against `downloaded.sha256`.

| File | Device |
|---|---|
| `classic-car.heic` | iPhone 12 Pro, portrait 3024x4032 |
| `shelf-christmas-decoration.heic` | Samsung |
| `chef-with-trumpet.heic` | iPad |

## Generated ICC profiles

Written once by moxcms 0.9.2 (`ColorProfile::new_display_p3().encode()` and
`ColorProfile::new_gray_with_gamma(2.2).encode()`), so the WIC tests can tag a JPEG
without a color library. Standard primaries and curves; no third-party content.

| Path | Profile |
|---|---|
| `icc/display-p3.icc` | Display P3 (RGB, 600 bytes) |
| `icc/gray-gamma-2.2.icc` | Gray, gamma 2.2 (316 bytes) |
