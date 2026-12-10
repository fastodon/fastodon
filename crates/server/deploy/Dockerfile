# syntax=docker/dockerfile:1.29
ARG BASE_REGISTRY=docker.io
ARG DEBIAN_VERSION=trixie

# ffmpeg and libvips are compiled from their pinned release tarballs, with the options the
# media pipeline relies on.
FROM ${BASE_REGISTRY}/debian:${DEBIAN_VERSION}-slim AS media-build

SHELL ["/bin/bash", "-o", "pipefail", "-o", "errexit", "-c"]

# hadolint ignore=DL3008
RUN apt-get update; \
  apt-get install -y --no-install-recommends \
  autoconf \
  automake \
  build-essential \
  libtool \
  meson \
  nasm \
  pkg-config \
  xz-utils \
  # libvips components
  libcgif-dev \
  libexif-dev \
  libexpat1-dev \
  libgirepository1.0-dev \
  libglib2.0-dev \
  libheif-dev \
  libhwy-dev \
  libimagequant-dev \
  libjpeg62-turbo-dev \
  liblcms2-dev \
  libspng-dev \
  libtiff-dev \
  libwebp-dev \
  # ffmpeg components
  libdav1d-dev \
  liblzma-dev \
  libmp3lame-dev \
  libopus-dev \
  libsnappy-dev \
  libvorbis-dev \
  libvpx-dev \
  libx264-dev \
  libx265-dev \
  ; \
  rm -rf /var/lib/apt/lists/*

FROM media-build AS libvips

# The checksum pins this version's tarball; change both together.
ARG VIPS_VERSION=8.19.0

WORKDIR /usr/local/libvips/src
ADD --checksum=sha256:a2eb91459bd12bbe25c5a76e186efb410f56291bec4b8939a40f80228c153464 \
  https://github.com/libvips/libvips/releases/download/v${VIPS_VERSION}/vips-${VIPS_VERSION}.tar.xz /usr/local/libvips/src/
RUN tar xf vips-${VIPS_VERSION}.tar.xz

WORKDIR /usr/local/libvips/src/vips-${VIPS_VERSION}
RUN meson setup build --prefix /usr/local/libvips --libdir=lib -Ddeprecated=false -Dintrospection=disabled -Dmodules=disabled -Dexamples=false

WORKDIR /usr/local/libvips/src/vips-${VIPS_VERSION}/build
RUN ninja && ninja install

FROM media-build AS ffmpeg

# The checksum pins this version's tarball; change both together.
ARG FFMPEG_VERSION=9.1

WORKDIR /usr/local/ffmpeg/src
ADD --checksum=sha256:0ac7c9b9806b58eda00a528dcba316a2f33d291d949438900efa811d04b051bd \
  https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n${FFMPEG_VERSION}.tar.gz /usr/local/ffmpeg/src/
RUN tar xf n${FFMPEG_VERSION}.tar.gz && mv FFmpeg-n${FFMPEG_VERSION} ffmpeg-${FFMPEG_VERSION}

WORKDIR /usr/local/ffmpeg/src/ffmpeg-${FFMPEG_VERSION}
RUN ./configure \
  --prefix=/usr/local/ffmpeg \
  --toolchain=hardened \
  --disable-debug \
  --disable-devices \
  --disable-doc \
  --disable-ffplay \
  --disable-network \
  --disable-static \
  --enable-ffmpeg \
  --enable-ffprobe \
  --enable-gpl \
  --enable-libdav1d \
  --enable-libmp3lame \
  --enable-libopus \
  --enable-libsnappy \
  --enable-libvorbis \
  --enable-libvpx \
  --enable-libwebp \
  --enable-libx264 \
  --enable-libx265 \
  --enable-shared \
  --enable-version3 \
  ; \
  make -j"$(nproc)"; \
  make install

FROM ${BASE_REGISTRY}/debian:${DEBIAN_VERSION}-slim

ARG UID=991
ARG GID=991

RUN apt-get update \
  && apt-get install -y --no-install-recommends \
  ca-certificates \
  curl \
  file \
  procps \
  tini \
  tzdata \
  libexpat1 \
  libglib2.0-0t64 \
  libcgif0 \
  libexif12 \
  libheif1 \
  libhwy1t64 \
  libimagequant0 \
  libjpeg62-turbo \
  liblcms2-2 \
  libspng0 \
  libtiff6 \
  libwebp7 \
  libwebpdemux2 \
  libwebpmux3 \
  libdav1d7 \
  libmp3lame0 \
  libopencore-amrnb0 \
  libopencore-amrwb0 \
  libopus0 \
  libsnappy1v5 \
  libtheora0 \
  libvorbis0a \
  libvorbisenc2 \
  libvorbisfile3 \
  libvpx9 \
  libx264-164 \
  libx265-215 \
  && rm -rf /var/lib/apt/lists/* \
  && groupadd -g "${GID}" mastodon \
  && useradd -l -u "${UID}" -g "${GID}" -m -d /opt/mastodon mastodon \
  && ln -s /opt/mastodon /mastodon

COPY --from=ffmpeg /usr/local/ffmpeg/bin/ffmpeg /usr/local/ffmpeg/bin/ffprobe /usr/local/bin/
COPY --from=ffmpeg /usr/local/ffmpeg/lib/libav* /usr/local/ffmpeg/lib/libsw* /usr/local/lib/
COPY --from=libvips /usr/local/libvips/bin/vips /usr/local/libvips/bin/vipsheader /usr/local/bin/
COPY --from=libvips /usr/local/libvips/lib/libvips* /usr/local/lib/
COPY share/mastodon/ /opt/mastodon/
COPY bin/ /usr/local/bin/
RUN ldconfig \
  && install -d -o mastodon -g mastodon /opt/mastodon/public/system /opt/mastodon/tmp \
  && ! ldd /usr/local/bin/mastodon /usr/local/bin/ffmpeg /usr/local/bin/vips | grep 'not found' \
  && ffmpeg -hide_banner -version > /dev/null \
  && ffprobe -hide_banner -version > /dev/null \
  && vips --version > /dev/null \
  && for applet in mastodon-db mastodon-prometheus-exporter mastodon-streaming mastodon-tasks mastodon-worker tootctl; do \
  test "$(readlink "/usr/local/bin/${applet}")" = mastodon; \
  done

WORKDIR /opt/mastodon
ENV RAILS_ROOT=/opt/mastodon \
  RAILS_ENV=production \
  NODE_ENV=production \
  RAILS_SERVE_STATIC_FILES=true \
  BIND=0.0.0.0 \
  PORT=3000 \
  LANG=C.UTF-8 \
  TZ=Etc/UTC \
  MALLOC_ARENA_MAX=2 \
  MASTODON_VERSION_PRERELEASE= \
  MASTODON_VERSION_METADATA= \
  SOURCE_COMMIT=4a065492ea6dc0fdb515bc1ded0b0c7a449ab5c6 \
  MASTODON_SIDEKIQ_READY_FILENAME=sidekiq_process_has_started_and_will_begin_processing_jobs
USER mastodon
EXPOSE 3000
ENTRYPOINT ["/usr/bin/tini", "--"]
CMD ["mastodon"]
