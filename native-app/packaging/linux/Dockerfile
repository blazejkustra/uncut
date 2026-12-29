# The headless server for Linux, built from the root of the repository:
#   docker build -f native-app/packaging/linux/Dockerfile -t uncut-server .
#   docker build -f native-app/packaging/linux/Dockerfile --target tarball -o release .
# With --platform linux/amd64 or linux/arm64 it is made for the other kind of computer.
# How to start it and connect: docker run --rm uncut-server --help

# Debian 12 is older than where the server runs, so the tarball also starts on Ubuntu 24.04.
FROM --platform=$BUILDPLATFORM rust:1.100.1-slim-bookworm AS tools
ARG TARGETARCH
RUN dpkg --add-architecture "$TARGETARCH" \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      ca-certificates cmake curl make pkg-config \
      "libfontconfig1-dev:$TARGETARCH" "libstdc++-12-dev:$TARGETARCH" \
      "$([ "$TARGETARCH" = amd64 ] && echo g++-x86-64-linux-gnu || echo g++-aarch64-linux-gnu)" \
 && rm -rf /var/lib/apt/lists/*
COPY native-app/packaging/linux/target.sh /usr/local/lib/uncut-target.sh

FROM tools AS whisper
ADD --checksum=sha256:7ab15dc88022d2425ad94dcffd8abbf1b6d7018089b4e48d6b40780738e0b445 \
  https://github.com/ggml-org/whisper.cpp/archive/refs/tags/v1.9.6.tar.gz /whisper.tar.gz
RUN . /usr/local/lib/uncut-target.sh \
 && mkdir /whisper && tar -xzf /whisper.tar.gz -C /whisper --strip-components 1 \
 && cmake -S /whisper -B /whisper/build -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR="$PROCESSOR" \
      -DCMAKE_C_COMPILER="$TRIPLET-gcc" -DCMAKE_CXX_COMPILER="$TRIPLET-g++" \
      -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF -DWHISPER_BUILD_TESTS=OFF \
 && cmake --build /whisper/build --target whisper-cli --parallel 4

FROM tools AS build
WORKDIR /src
COPY . .
COPY --from=whisper /whisper/build/bin/whisper-cli /whisper/LICENSE /whisper/
RUN --mount=type=cache,id=uncut-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=uncut-target,target=/target \
    . /usr/local/lib/uncut-target.sh \
 && cd native-app \
 && rustup target add "$RUST_TARGET" \
 && cargo build --release --locked --jobs 4 --target "$RUST_TARGET" -p uncut-server --bin uncut-server \
 && mkdir -p /out/bin \
 && cp "/target/$RUST_TARGET/release/uncut-server" /out/bin/ \
 && cp packaging/linux/uncut-server ../LICENSE ../THIRD_PARTY_NOTICES /out/ \
 && mkdir /out/fonts && cp assets/fonts/*-OFL.txt /out/fonts/ \
 && cp /whisper/whisper-cli /out/bin/ && cp /whisper/LICENSE /out/LICENSE.whisper.cpp \
 && chmod 755 /out/uncut-server

FROM build AS archive
RUN tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode=u+rwX,go+rX,go-w \
      --transform "s,^out,uncut-server-linux-$TARGETARCH," -C / -cf - out \
  | gzip -n -9 > "/uncut-server-linux-$TARGETARCH.tar.gz"

FROM scratch AS tarball
COPY --from=archive /uncut-server-linux-*.tar.gz /

FROM debian:trixie-slim AS image
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ca-certificates curl ffmpeg fonts-noto-cjk fonts-noto-color-emoji fonts-noto-core git \
      libfontconfig1 libvulkan1 mesa-vulkan-drivers procps \
 && rm -rf /var/lib/apt/lists/*
# HOME is the volume: the token, settings, projects and a claude login all outlive the container.
RUN useradd --home-dir /data --create-home --shell /bin/bash uncut
COPY --from=build /out /opt/uncut
ENV PATH="/data/.local/bin:$PATH"
USER uncut
WORKDIR /data
VOLUME /data
EXPOSE 8790
ENTRYPOINT ["/opt/uncut/uncut-server", "--host", "0.0.0.0"]
