#!/bin/sh
# Build Zora v4.0 (zorad) static x86_64-unknown-linux-musl binary + CO-RE eBPF
# inside a cached Docker builder on PVE CT 102 (never commits binaries to git).
#
# Environment overrides:
#   CT102_SSH      SSH destination for CT 102 (default: root@192.168.1.80)
#   CT102_PORT     SSH port for CT 102 (default: 22)
#   BUILDER_DIR    Remote staging root (default: /var/lib/zora-v4-builder)
#   IMAGE_NAME     Docker builder image tag (default: zora-v4-builder:latest)
#   REBUILD_IMAGE  Set to 1 to force docker build (default: 0)
#   SKIP_TESTS     Set to 1 to skip cargo test --workspace (default: 0)
#   LOCAL_MODE     Set to 1 when running directly on CT 102 (default: 0)

set -eu

CT102_SSH="${CT102_SSH:-root@192.168.1.80}"
CT102_PORT="${CT102_PORT:-22}"
BUILDER_DIR="${BUILDER_DIR:-/var/lib/zora-v4-builder}"
IMAGE_NAME="${IMAGE_NAME:-zora-v4-builder:latest}"
REBUILD_IMAGE="${REBUILD_IMAGE:-0}"
SKIP_TESTS="${SKIP_TESTS:-0}"
LOCAL_MODE="${LOCAL_MODE:-0}"

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "${SCRIPT_DIR}/.." && pwd)
SRC_DIR="${REPO_ROOT}/zorad"

if [ ! -d "${SRC_DIR}" ]; then
    printf 'error: missing source directory: %s\n' "${SRC_DIR}" >&2
    exit 1
fi

if [ ! -f "${SRC_DIR}/Dockerfile.builder" ]; then
    printf 'error: missing %s/Dockerfile.builder\n' "${SRC_DIR}" >&2
    exit 1
fi

run_remote() {
    if [ "${LOCAL_MODE}" = "1" ]; then
        sh -eu -c "$1"
    else
        ssh -p "${CT102_PORT}" -o BatchMode=yes -o ConnectTimeout=10 "${CT102_SSH}" "$1"
    fi
}

sync_source() {
    printf '[1/4] Syncing zorad/ -> %s:%s/src/\n' "${CT102_SSH}" "${BUILDER_DIR}"
    run_remote "mkdir -p '${BUILDER_DIR}/src' '${BUILDER_DIR}/out'"

    if [ "${LOCAL_MODE}" = "1" ]; then
        if command -v rsync >/dev/null 2>&1; then
            rsync -az --delete \
                --exclude 'target/' \
                --exclude 'out/' \
                --exclude '*.bpf.o' \
                --exclude 'ebpf/*.o' \
                "${SRC_DIR}/" "${BUILDER_DIR}/src/"
        else
            rm -rf "${BUILDER_DIR}/src"
            mkdir -p "${BUILDER_DIR}/src"
            (cd "${SRC_DIR}" && tar \
                --exclude='./target' \
                --exclude='./out' \
                --exclude='*.bpf.o' \
                -cf - .) | (cd "${BUILDER_DIR}/src" && tar -xf -)
        fi
        return 0
    fi

    if command -v rsync >/dev/null 2>&1 && run_remote "command -v rsync >/dev/null 2>&1"; then
        rsync -az --delete \
            -e "ssh -p ${CT102_PORT} -o BatchMode=yes -o ConnectTimeout=10" \
            --exclude 'target/' \
            --exclude 'out/' \
            --exclude '*.bpf.o' \
            --exclude 'ebpf/*.o' \
            "${SRC_DIR}/" "${CT102_SSH}:${BUILDER_DIR}/src/"
    else
        run_remote "rm -rf '${BUILDER_DIR}/src' && mkdir -p '${BUILDER_DIR}/src'"
        (cd "${SRC_DIR}" && tar \
            --exclude='./target' \
            --exclude='./out' \
            --exclude='*.bpf.o' \
            -cf - .) \
            | ssh -p "${CT102_PORT}" -o BatchMode=yes -o ConnectTimeout=10 "${CT102_SSH}" \
                "tar -xf - -C '${BUILDER_DIR}/src'"
    fi
}

ensure_builder_image() {
    printf '[2/4] Ensuring Docker builder image %s\n' "${IMAGE_NAME}"
    run_remote "set -eu
        cd '${BUILDER_DIR}/src'
        HASH_FILE='${BUILDER_DIR}/.dockerfile.sha256'
        NEW_HASH=\$(sha256sum Dockerfile.builder | awk '{print \$1}')
        OLD_HASH=\$(cat \"\${HASH_FILE}\" 2>/dev/null || true)
        NEED_BUILD='${REBUILD_IMAGE}'
        if ! docker image inspect '${IMAGE_NAME}' >/dev/null 2>&1; then
            NEED_BUILD=1
        elif [ \"\${NEW_HASH}\" != \"\${OLD_HASH}\" ]; then
            NEED_BUILD=1
        fi
        if [ \"\${NEED_BUILD}\" = '1' ]; then
            docker build -f Dockerfile.builder -t '${IMAGE_NAME}' .
            printf '%s\n' \"\${NEW_HASH}\" > \"\${HASH_FILE}\"
        else
            echo 'Reusing cached builder image (${IMAGE_NAME})'
        fi
        docker volume create zora-cargo-cache >/dev/null
        docker volume create zora-target-cache >/dev/null
    "
}

run_container_build() {
    printf '[3/4] Compiling CO-RE eBPF, running tests, and building x86_64-unknown-linux-musl\n'
    run_remote "set -eu
        docker run --rm \
            -v '${BUILDER_DIR}/src:/src' \
            -v '${BUILDER_DIR}/out:/out' \
            -v 'zora-cargo-cache:/usr/local/cargo/registry' \
            -v 'zora-target-cache:/work/target' \
            -e CARGO_TARGET_DIR=/work/target \
            -e RUSTFLAGS='-C target-feature=+crt-static' \
            -e SKIP_TESTS='${SKIP_TESTS}' \
            -w /src \
            '${IMAGE_NAME}' \
            sh -eu -c '
                # 1. Compile CO-RE eBPF TCX object (preserve -g BTF; never llvm-strip -g)
                if [ -f ebpf/zora_tcx.bpf.c ]; then
                    echo \"==> Compiling ebpf/zora_tcx.bpf.o (clang -target bpf)\"
                    clang -O2 -g -target bpf -mcpu=v3 -D__TARGET_ARCH_x86 \
                        -I/usr/include -I/usr/include/x86_64-linux-gnu \
                        -c ebpf/zora_tcx.bpf.c -o ebpf/zora_tcx.bpf.o
                    ls -lh ebpf/zora_tcx.bpf.o
                else
                    echo \"error: missing ebpf/zora_tcx.bpf.c\" >&2
                    exit 1
                fi

                # 2. Run workspace unit tests
                if [ \"\${SKIP_TESTS}\" != \"1\" ]; then
                    echo \"==> Running cargo test --workspace\"
                    cargo test --workspace
                fi

                # 3. Build static x86_64-unknown-linux-musl release binary
                echo \"==> Building release binary (x86_64-unknown-linux-musl)\"
                cargo build --release --target x86_64-unknown-linux-musl --bin zorad

                BIN=\"/work/target/x86_64-unknown-linux-musl/release/zorad\"
                OUT=\"/out/zorad-x86_64-musl\"
                cp \"\${BIN}\" \"\${OUT}\"
                strip \"\${OUT}\"
                chmod 755 \"\${OUT}\"

                # 4. Verify static linking (zero dynamic libc/libubus/libbpf deps)
                FILE_OUT=\$(file \"\${OUT}\")
                echo \"==> \${FILE_OUT}\"
                case \"\${FILE_OUT}\" in
                    *\"statically linked\"*|*\"static-pie linked\"*) ;;
                    *)
                        echo \"error: binary is not statically linked!\" >&2
                        exit 1
                        ;;
                esac
                if ldd \"\${OUT}\" 2>&1 | grep -q \"=>\"; then
                    echo \"error: dynamic shared libraries detected via ldd!\" >&2
                    ldd \"\${OUT}\" >&2
                    exit 1
                fi

                (cd /out && sha256sum zorad-x86_64-musl > zorad-x86_64-musl.sha256)
                ls -lh \"\${OUT}\" \"\${OUT}.sha256\"
                cat \"\${OUT}.sha256\"
            '
    "
}

print_summary() {
    printf '[4/4] Build complete on %s\n' "${CT102_SSH}"
    printf '  Artifact : %s/out/zorad-x86_64-musl\n' "${BUILDER_DIR}"
    printf '  Checksum : %s/out/zorad-x86_64-musl.sha256\n' "${BUILDER_DIR}"
    printf '  Deploy   : ssh -p %s %s "scp -P 8622 %s/out/zorad-x86_64-musl root@192.168.1.5:/tmp/zorad"\n' \
        "${CT102_PORT}" "${CT102_SSH}" "${BUILDER_DIR}"
}

sync_source
ensure_builder_image
run_container_build
print_summary
