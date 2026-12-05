FROM ubuntu:26.04 AS base
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates git e2fsprogs tzdata libgnutls30t64 libpixman-1-0 libpng16-16t64 \
    libsasl2-2 libudev1 libseccomp2 libfdt1 libnuma1 libglib2.0-0t64 libibverbs1 \
    libbpf1 libfuse3-4 libaio1t64 liburing2 libkmod2 \
 && rm -rf /var/lib/apt/lists/*
COPY container-runtime/go/ /opt/go/
ENV GOROOT=/opt/go

FROM base AS build
WORKDIR /src
COPY backend/go.mod backend/go.sum ./
RUN /opt/go/bin/go mod download
COPY backend/*.go ./
RUN CGO_ENABLED=0 /opt/go/bin/go build -mod=readonly -trimpath -buildvcs=false -o /tmp/amdl-web .

FROM base
ENV HOME=/home/wangs TZ=Asia/Hong_Kong \
    AMDL_RUNTIME=/opt/amdl AMDL_STATE=/state AMDL_MUSIC=/home/wangs/Music \
    AMDL_MANAGE_WRAPPER=1 AMDL_GO=/opt/go/bin/go AMDL_MOUNT_SOURCE="" \
    GOCACHE=/state/engine/go-build GOMODCACHE=/state/engine/go-mod \
    PATH=/opt/amdl/app/bin:/opt/go/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
COPY container-runtime/qemu/ /opt/amdl/qemu/
COPY container-runtime/vmlinuz container-runtime/wrapper-initramfs.cpio.gz /opt/amdl/
COPY static/ /opt/amdl/app/static/
COPY ffmpeg-licenses/ /opt/amdl/app/ffmpeg-licenses/
COPY config.default.yaml wrapper-vm.sh amdl-track-events.patch catalog.go catalog_plan.go /opt/amdl/app/
COPY bin/amdl bin/amdl-catalog bin/ffmpeg /opt/amdl/app/bin/
COPY --from=build /tmp/amdl-web /opt/amdl/app/bin/amdl-web
WORKDIR /opt/amdl/app
USER 1000:1000
HEALTHCHECK --interval=15s --timeout=5s --start-period=60s CMD ["/opt/amdl/app/bin/amdl-web", "--health"]
ENTRYPOINT ["/opt/amdl/app/bin/amdl-web"]
