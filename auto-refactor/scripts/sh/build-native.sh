#!/usr/bin/env bash
# ==============================================================================
# 模块归属: auto-refactor 静态分析引擎 (Rust Native Core 构建脚本)
# 文件路径: auto-refactor/scripts/sh/build-native.sh
# 架构定位: 原生加速核心编译与部署脚本 (Bash)，与 build-native.ps1 保持同构
# 依赖与触发: 触发方: 本地 CLI / CI | 上游: cargo build --release | 下游: crates/auto-refactor-core/index.node
# 职责说明: 编译 auto-refactor-core release cdylib 并部署最新的动态库至 index.node
# 退出语义与设计依据: 退出码: 0=编译部署成功, 1=编译或产物定位失败, 2=用法错误
# ------------------------------------------------------------------------------
# 用法示例:
#   bash auto-refactor/scripts/sh/build-native.sh
# ==============================================================================
set -euo pipefail

for arg in "$@"; do
    case "$arg" in
        --help|-h|-Help)
            echo "用法: bash auto-refactor/scripts/sh/build-native.sh [--help]"
            exit 0
            ;;
        *)
            echo "✖ BLOCK  未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
CRATES_DIR="${PROJECT_ROOT}/crates"
CRATE_DIR="${CRATES_DIR}/auto-refactor-core"
DEST_INDEX_NODE="${CRATE_DIR}/index.node"

if ! command -v cargo >/dev/null 2>&1; then
    echo "✖ BLOCK  cargo 工具链缺失，无法编译 auto-refactor-core。" >&2
    exit 1
fi

BUILD_ARGS=(build --release)
case "$(uname -s 2>/dev/null || echo '')" in
    MINGW*|MSYS*|CYGWIN*) BUILD_ARGS=("+stable-x86_64-pc-windows-gnu" build --release) ;;
esac

echo "--- Building Rust Native Acceleration Core ---"
echo "Crate directory: ${CRATE_DIR}"
echo "Executing: cargo ${BUILD_ARGS[*]}"

if ! (cd "${CRATE_DIR}" && cargo "${BUILD_ARGS[@]}"); then
    echo "✖ BLOCK Failed to compile Rust native core." >&2
    exit 1
fi

TARGET_ROOTS=()
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
    TARGET_ROOTS+=("${CARGO_TARGET_DIR}")
fi
TARGET_ROOTS+=("${CRATES_DIR}/target" "${CRATE_DIR}/target")

EXISTING=()
for root in "${TARGET_ROOTS[@]}"; do
    for sub in "x86_64-pc-windows-gnu/release" "release"; do
        for bin in "auto_refactor_core.dll" "libauto_refactor_core.so" "libauto_refactor_core.dylib"; do
            candidate="${root}/${sub}/${bin}"
            if [[ -f "${candidate}" ]]; then
                EXISTING+=("${candidate}")
            fi
        done
    done
done

if [[ "${#EXISTING[@]}" -eq 0 ]]; then
    echo "✖ BLOCK Compiled native dynamic library not found in target directories." >&2
    exit 1
fi

BUILT_ARTIFACT=$(ls -1t "${EXISTING[@]}" | head -n 1)
echo "Deploying artifact from ${BUILT_ARTIFACT} to ${DEST_INDEX_NODE}"
cp -f "${BUILT_ARTIFACT}" "${DEST_INDEX_NODE}"

BYTES=$(wc -c < "${DEST_INDEX_NODE}" | tr -d '[:space:]')
SIZE_KB=$(awk -v b="${BYTES}" 'BEGIN { printf "%.1f", b / 1024 }')
echo "✔ Native binary deployed successfully."
echo "Size: ${SIZE_KB} KB"
exit 0
