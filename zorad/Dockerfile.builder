# Zora v4.0 (zorad) static musl + CO-RE eBPF builder image
# Base: Ubuntu 24.04 LTS for Clang/LLVM CO-RE BPF + Rust stable x86_64-unknown-linux-musl
FROM ubuntu:24.04

ENV DEBIAN_FRONTEND=noninteractive \
    RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

RUN apt-get update -qq \
    && apt-get install -y --no-install-recommends \
        curl \
        ca-certificates \
        build-essential \
        pkg-config \
        clang \
        llvm \
        libbpf-dev \
        linux-libc-dev \
        musl-tools \
        file \
    && rm -rf /var/lib/apt/lists/*

# Install Rust stable + clippy + x86_64 musl target into /usr/local so
# persistent registry cache volumes mounted at /usr/local/cargo/registry
# never shadow /usr/local/cargo/bin/cargo.
RUN curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs \
        | sh -s -- -y --default-toolchain stable --profile minimal --component clippy \
    && rustup target add x86_64-unknown-linux-musl \
    && rustc --version \
    && cargo --version \
    && clang --version

WORKDIR /src
