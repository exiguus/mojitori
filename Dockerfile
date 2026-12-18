# syntax=docker/dockerfile:1

FROM debian:testing-slim AS build

ARG DEBIAN_FRONTEND=noninteractive

RUN --mount=type=cache,target=/var/cache/apt,sharing=locked \
    --mount=type=cache,target=/var/lib/apt/lists,sharing=locked \
    apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential \
        ca-certificates \
        cargo \
        curl \
        dpkg-dev \
        gettext \
        libadwaita-1-dev \
        libgtk-4-dev \
        libvulkan-dev \
        meson \
        ninja-build \
        patchelf \
        pkg-config \
        rustc \
        unzip

WORKDIR /src
COPY . .

RUN --mount=type=cache,id=mojitori-downloads,target=/tmp/downloads,sharing=locked \
    --mount=type=cache,id=mojitori-cargo,target=/root/.cargo,sharing=locked \
    --mount=type=cache,id=mojitori-target,target=/src/build/src,sharing=locked \
    set -eux; \
    arch="$(dpkg --print-architecture)"; \
    runtime_libdir=/usr/lib/mojitori; \
    case "$arch" in \
        amd64) \
            ort_url="https://files.pythonhosted.org/packages/24/11/6cd5f840be97819cbd172bacc1868726ab5fa54ceaaa79508c5a64e61233/onnxruntime_webgpu-1.27.0-cp312-cp312-manylinux_2_27_x86_64.manylinux_2_28_x86_64.whl"; \
            ort_sha256="fe5e49e00ad71bc667316d57670bfbf525438783d4a3468e0d337314ec985cbe"; \
            ;; \
        arm64) \
            ort_url="https://files.pythonhosted.org/packages/84/86/c3b6b17745a1997d784dadc9bd88d713d2e6721139a5a0e885b28cfb79b1/onnxruntime-1.27.0-cp312-cp312-manylinux_2_27_aarch64.manylinux_2_28_aarch64.whl"; \
            ort_sha256="c6fddce0539a4898c7bef35b052ffd37935b2190e35488eab99ce91887743ea1"; \
            ;; \
        *) echo "Unsupported Debian architecture: $arch" >&2; exit 1 ;; \
    esac; \
    download_verified() { \
        url="$1"; sha256="$2"; destination="$3"; \
        if [ -f "$destination" ] && echo "$sha256  $destination" | sha256sum -c - >/dev/null 2>&1; then return; fi; \
        curl -fsSL --retry 3 "$url" -o "$destination.part"; \
        echo "$sha256  $destination.part" | sha256sum -c -; \
        mv "$destination.part" "$destination"; \
    }; \
    mkdir -p /tmp/downloads/ort /tmp/downloads/models "$runtime_libdir"; \
    download_verified "$ort_url" "$ort_sha256" /tmp/downloads/ort/onnxruntime.whl; \
    unzip -p /tmp/downloads/ort/onnxruntime.whl onnxruntime/capi/libonnxruntime.so.1.27.0 > "$runtime_libdir/libonnxruntime.so.1.27.0"; \
    unzip -p /tmp/downloads/ort/onnxruntime.whl onnxruntime/capi/libonnxruntime_providers_shared.so > "$runtime_libdir/libonnxruntime_providers_shared.so"; \
    ln -s libonnxruntime.so.1.27.0 "$runtime_libdir/libonnxruntime.so.1"; \
    ln -s libonnxruntime.so.1.27.0 "$runtime_libdir/libonnxruntime.so"; \
    model_dir=/tmp/downloads/models; \
    mkdir -p "$model_dir/det" "$model_dir/rec" "$model_dir/doc_ori" \
        "$model_dir/textline_ori" "$model_dir/layout" "$model_dir/table"; \
    download_verified "https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_det_onnx/resolve/main/inference.onnx" "eb13b44b25bb36f89528b68720af8a61d9cf381176107f465db1757b65d086e1" "$model_dir/det/inference.onnx"; \
    download_verified "https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_det_onnx/resolve/main/inference.yml" "7298d5ead546584af2504d03355f881ac7a7bc0eb1e282d3e159277c1d0af871" "$model_dir/det/inference.yml"; \
    download_verified "https://huggingface.co/PaddlePaddle/PP-OCRv6_medium_rec_onnx/resolve/main/inference.onnx" "9c09abf0957f7968c7586464b7397b84ad2387a0497a351af40e9acc71b673ba" "$model_dir/rec/inference.onnx"; \
    download_verified "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/b03f46425e8ff4442b268ce449e3eef758146cd4/ppocr/utils/dict/ppocrv6_dict.txt" "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d" "$model_dir/rec/ppocrv6_dict.txt"; \
    download_verified "https://huggingface.co/marsena/paddleocr-onnx-models/resolve/main/PP-LCNet_x1_0_doc_ori_infer.onnx" "5dcaf4e3359c35af086f64445ceefab0b4461ad5de752ca89e1d2a0fbefd37f5" "$model_dir/doc_ori/PP-LCNet_x1_0_doc_ori_infer.onnx"; \
    download_verified "https://huggingface.co/marsena/paddleocr-onnx-models/resolve/main/PP-LCNet_x1_0_textline_ori_infer.onnx" "de969b5e7f190eed156e48cd0cc7ff3a802cf38d49e35bdd3e4dc5ebb71f11c6" "$model_dir/textline_ori/PP-LCNet_x1_0_textline_ori_infer.onnx"; \
    download_verified "https://github.com/GreatV/oar-ocr/releases/download/v0.11.2/pp-doclayoutv4.onnx" "88729081d05408c7435a0c8766dc62f03d655767cca220bae00742e7a0cdf49a" "$model_dir/layout/pp-doclayoutv4.onnx"; \
    download_verified "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/pp-lcnet_x1_0_table_cls.onnx" "61ed75151cadba903ec5182f1ffc59e961e52de501c61c5ffeb466346fc65040" "$model_dir/table/pp-lcnet_x1_0_table_cls.onnx"; \
    download_verified "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/slanet_plus.onnx" "3a96a71719247c5d94992fca31266b598c54740388de371f0c75077e2a9e0b55" "$model_dir/table/slanet_plus.onnx"; \
    download_verified "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0/table_structure_dict_ch.txt" "68d344a84b726e043f390122240ff2b2ced2949b2a80ce9b61ae955054d190ef" "$model_dir/table/table_structure_dict_ch.txt"; \
    mkdir -p /tmp/package/usr/share/mojitori/models; \
    cp -a "$model_dir"/. /tmp/package/usr/share/mojitori/models/; \
    meson setup build --prefix=/usr --libdir=lib --buildtype=release; \
    CARGO_HOME=/root/.cargo CARGO_BUILD_JOBS=3 \
    ORT_LIB_PATH="$runtime_libdir" ORT_PREFER_DYNAMIC_LINK=1 \
        DESTDIR=/tmp/package meson install -C build; \
    patchelf --set-rpath '$ORIGIN/../lib/mojitori' /tmp/package/usr/bin/mojitori; \
    glib-compile-schemas /tmp/package/usr/share/glib-2.0/schemas; \
    mkdir -p "/tmp/package$runtime_libdir" /out; \
    cp -a "$runtime_libdir"/libonnxruntime.so* "$runtime_libdir"/libonnxruntime_providers_shared.so "/tmp/package$runtime_libdir/"; \
    patchelf --set-rpath '$ORIGIN' "/tmp/package$runtime_libdir/libonnxruntime.so.1.27.0"; \
    mkdir -p /tmp/package/DEBIAN; \
        mkdir -p debian; \
        printf 'Source: mojitori\nSection: graphics\nPriority: optional\nMaintainer: Mojitori contributors\n\nPackage: mojitori\nArchitecture: any\nDepends: ${shlibs:Depends}\nDescription: Extract text from images with OCR\n' > debian/control; \
    version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)"; \
    test -n "$version"; \
    shlibs_deps="$(dpkg-shlibdeps -O --ignore-missing-info -S/tmp/package \
        -e/tmp/package/usr/bin/mojitori \
        -e/tmp/package$runtime_libdir/libonnxruntime.so.1.27.0 \
        -e/tmp/package$runtime_libdir/libonnxruntime_providers_shared.so \
        -l/tmp/package$runtime_libdir | sed -n 's/^shlibs:Depends=//p')"; \
    test -n "$shlibs_deps"; \
    printf 'Package: mojitori\nVersion: %s\nArchitecture: %s\nMaintainer: Mojitori contributors\nSection: graphics\nPriority: optional\nDepends: %s, libvulkan1\nDescription: Extract text from images with OCR\n' \
        "$version" "$arch" "$shlibs_deps" > /tmp/package/DEBIAN/control; \
    dpkg-deb --build --root-owner-group /tmp/package "/out/mojitori_${version}_${arch}.deb"

FROM scratch AS artifact
COPY --from=build /out/ /
