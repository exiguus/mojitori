# Mojitori

Extract text from images

## Features

- **High accuracy**: Built on PP-OCRv6, a lightweight, high-performance optical character recognition engine.
- **Multilingual**: Can extract text from English, Chinese, Japanese, and 46 Latin-script languages.
- **Fully offline**: No internet connection required.
- **Hardware accelerated**: GPU accelerated, falling back to CPU.

<!--
## Installation

The latest official release can be downloaded from Flathub.

<a href='https://flathub.org/apps/details/net.trowell.mojitori'><img width='240' alt='Download on Flathub' src='https://flathub.org/api/badge?svg&locale=en'/></a>
-->

## Build a Debian package

Build the package with Docker Buildx and export the `.deb` to `dist/`:

```sh
docker buildx build \
  --resource cpu-quota=300000 \
  --resource memory=4g \
  --platform linux/amd64 \
  --output type=local,dest=dist .
```

The build is capped at three CPU cores (75% of a four-core machine) and 4 GB of
memory. Use `--platform linux/arm64` to build an ARM64 package. The build
downloads the OCR models and includes them, along with ONNX Runtime, in the
package. BuildKit cache mounts retain apt and Cargo artifacts and the model
downloads between builds. The resulting package targets Debian testing or a
compatible newer release.

## Code of Conduct

The [GNOME Code of Conduct](https://conduct.gnome.org/) applies when interacting with this project.

## License

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.
