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

## Command-line OCR

Extract text from one image and print the paragraphs to standard output:

```sh
mojitori --help
mojitori --text /path/to/image.png
mojitori --text /path/to/image.png --process
```

The help command lists the available CLI options. Errors are printed to standard
error and return a nonzero exit status. Add `--process` to show a spinner on
standard error while OCR runs; it appears only when standard error is an
interactive terminal, leaving standard output available for the recognized
text. On Debian or Ubuntu systems with Intel graphics, install Mesa's Vulkan
driver to enable GPU acceleration:

```sh
sudo apt install mesa-vulkan-drivers
```

ONNX Runtime's WebGPU backend may print Vulkan warnings, including reduced
dynamic buffer limits. These are driver capability notices; if OCR completes,
the recognized text is still printed to standard output. Without a usable
Vulkan driver, OCR falls back to the CPU.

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
package. The bundled ONNX Runtime libraries use a Mojitori-private directory
to avoid overwriting files owned by Debian's ONNX Runtime packages. BuildKit
cache mounts retain apt and Cargo artifacts and the model downloads between
builds. The resulting package targets Debian testing or a compatible newer
release.

## Code of Conduct

The [GNOME Code of Conduct](https://conduct.gnome.org/) applies when interacting with this project.

## License

This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.

This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.
