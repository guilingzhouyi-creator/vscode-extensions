#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 构建与工具链 (Taxis · 本机 x86-64-v3 + LLVM PGO 优化构建)
# 文件路径: fractal-git/scripts/sh/build-pgo-native.sh
# 架构定位: 本机微架构与 PGO 二阶段极速构建 Runner (Bash)，与 build-pgo-native.ps1 同构
# 依赖与触发: 触发方: 本地优化安装 | 上游: cargo-pgo / llvm-tools-preview | 下游: target/dist/taxis-native-v3-pgo
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
MANIFEST="${PROJECT_ROOT}/Cargo.toml"

INSTALL=0
SKIP_BENCH=0
NO_PGO=0
for arg in "$@"; do
    case "$arg" in
        --install|-Install) INSTALL=1 ;;
        --skip-bench|-SkipBench) SKIP_BENCH=1 ;;
        --no-pgo|-NoPgo) NO_PGO=1 ;;
        --help|-h|-Help)
            echo "用法: bash fractal-git/scripts/sh/build-pgo-native.sh [--install] [--skip-bench] [--no-pgo] [--help]"
            echo "选项:"
            echo "  --install     将生成的原生优化版 taxis 安装到 CARGO_HOME/bin"
            echo "  --skip-bench  跳过 PGO 训练中的 bench 负载"
            echo "  --no-pgo      跳过 PGO，直接构建 x86-64-v3 + Fat LTO 版 taxis"
            echo "  --help        显示此帮助信息"
            exit 0
            ;;
        *)
            echo "BLOCK  未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

if ! command -v cargo >/dev/null 2>&1 || ! command -v rustc >/dev/null 2>&1; then
    echo "BLOCK  cargo/rustc 工具链缺失，无法执行原生优化构建。" >&2
    exit 1
fi

export CARGO_INCREMENTAL=0
unset RUSTFLAGS || true
unset CARGO_ENCODED_RUSTFLAGS || true
V3_CFG='target."cfg(any(target_arch = \"x86_64\", target_arch = \"x86\"))".rustflags=["-C","target-cpu=x86-64-v3"]'

cd "$PROJECT_ROOT"
TARGET_DIR="$(cargo metadata --no-deps --format-version 1 --manifest-path "$MANIFEST" | node -e "const fs=require('fs');process.stdout.write(JSON.parse(fs.readFileSync(0,'utf8')).target_directory);")"
SYSROOT="$(rustc --print sysroot)"
HOST_TRIPLE="$(rustc -vV | awk '/^host:/{print $2}')"
HAS_PROFILER=0
if compgen -G "${SYSROOT}/lib/rustlib/${HOST_TRIPLE}/lib/*profiler_builtins*" >/dev/null 2>&1; then
    HAS_PROFILER=1
fi

OUT_DIR="${TARGET_DIR}/dist"
mkdir -p "$OUT_DIR"

if [[ "$NO_PGO" -eq 0 && "$HAS_PROFILER" -eq 1 ]] && command -v cargo-pgo >/dev/null 2>&1; then
    echo "=== [PGO 1/3] Cleaning stale PGO profiles ==="
    cargo pgo clean

    echo "=== [PGO 2/3] Instrumenting & collecting workload profile (x86-64-v3) ==="
    cargo pgo build -- --manifest-path "$MANIFEST" --config "$V3_CFG" --bin taxis-dev --features dev-ops

    INST_BIN="$(find "$TARGET_DIR" -maxdepth 3 -type f \( -name taxis-dev -o -name taxis-dev.exe \) 2>/dev/null | head -n 1 || true)"
    if [[ -z "$INST_BIN" || ! -f "$INST_BIN" ]]; then
        echo "BLOCK  Instrumented taxis-dev binary not found under $TARGET_DIR" >&2
        exit 1
    fi

    mkdir -p "${TARGET_DIR}/pgo-profiles"
    export LLVM_PROFILE_FILE="${TARGET_DIR}/pgo-profiles/taxis_%m_%p.profraw"

    echo "  Training profile via kernel audit ..."
    "$INST_BIN" audit kernel --topology --boundary --git-parity --require-git --contract-check --bridge --project-root "$PROJECT_ROOT"
    if [[ "$SKIP_BENCH" -eq 0 ]]; then
        echo "  Training profile via SIMD & revset benchmarks ..."
        "$INST_BIN" bench --level 1 --iterations 1 >/dev/null
    fi

    echo "=== [PGO 3/3] Building PGO-optimized native taxis-dev (x86-64-v3) ==="
    cargo pgo optimize -- --manifest-path "$MANIFEST" --config "$V3_CFG" --bin taxis-dev --features dev-ops
    OUT_BIN="${OUT_DIR}/taxis-native-v3-pgo"
else
    if [[ "$NO_PGO" -eq 0 && "$HAS_PROFILER" -eq 0 ]]; then
        echo "INFO  Target '${HOST_TRIPLE}' lacks libprofiler_builtins; building non-PGO x86-64-v3 Fat LTO release."
    fi
    echo "=== [Native v3] Building x86-64-v3 + Fat LTO taxis-dev ==="
    cargo build --release --manifest-path "$MANIFEST" --config "$V3_CFG" --bin taxis-dev --features dev-ops
    INST_BIN="$(find "$TARGET_DIR" -maxdepth 3 -type f \( -name taxis-dev -o -name taxis-dev.exe \) 2>/dev/null | head -n 1 || true)"
    if [[ -z "$INST_BIN" || ! -f "$INST_BIN" ]]; then
        echo "BLOCK  Built taxis-dev binary not found under $TARGET_DIR" >&2
        exit 1
    fi
    OUT_BIN="${OUT_DIR}/taxis-native-v3"
fi

cp -f "$INST_BIN" "$OUT_BIN"
echo "✔ Built native v3 binary -> $OUT_BIN"

if [[ "$INSTALL" -eq 1 ]]; then
    CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
    mkdir -p "${CARGO_HOME_DIR}/bin"
    cp -f "$OUT_BIN" "${CARGO_HOME_DIR}/bin/$(basename "$INST_BIN")"
    echo "✔ Installed PGO+v3 taxis -> ${CARGO_HOME_DIR}/bin/$(basename "$INST_BIN")"
fi
exit 0
