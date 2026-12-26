#!/usr/bin/env bash
# ==============================================================================
# 模块归属: auto-refactor 静态分析引擎 (Rust Workspace 门禁)
# 文件路径: auto-refactor/scripts/sh/gate-rust.sh
# 架构定位: 三级 Rust 质量门禁 Runner (Bash)，与 gate-rust.ps1 保持同构
# 依赖与触发: 触发方: 本地 CLI / CI / 预推送 | 上游: cargo (clippy/rustfmt/test) | 运行时: Bash 4+
# 职责说明: 固定统一工具链，依次执行 clippy -D warnings、rustfmt --check 与 crates 工作区单元测试
# 退出语义与设计依据: 退出码: 0=三级全通过, 1=存在阻断违规或工具链缺失, 2=用法错误
# ------------------------------------------------------------------------------
# 用法示例:
#   bash auto-refactor/scripts/sh/gate-rust.sh
#   bash auto-refactor/scripts/sh/gate-rust.sh --fast
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
CRATES_DIR="${PROJECT_ROOT}/crates"
MANIFEST="${CRATES_DIR}/Cargo.toml"

FAST_MODE=0
for arg in "$@"; do
    case "$arg" in
        --fast|-f|-Fast) FAST_MODE=1 ;;
        --help|-h|-Help)
            echo "用法: bash auto-refactor/scripts/sh/gate-rust.sh [选项]"
            echo "选项:"
            echo "  --fast, -f, -Fast   限制测试线程数以缩短本地回归耗时"
            echo "  --help, -h, -Help   显示此帮助信息"
            exit 0
            ;;
        *)
            echo "✖ BLOCK  未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

echo "================================================================="
echo "  auto-refactor Rust Workspace Quality Gate (Bash)"
echo "================================================================="

if [[ ! -f "${MANIFEST}" ]]; then
    echo "✖ BLOCK  Cargo.toml 缺失: ${MANIFEST}" >&2
    exit 1
fi

cd "${CRATES_DIR}" || exit 1

if ! command -v cargo >/dev/null 2>&1; then
    echo "✖ BLOCK  cargo 工具链缺失，Rust 质量门禁无法执行。" >&2
    exit 1
fi

TOOLCHAIN_ARGS=()
case "$(uname -s 2>/dev/null || echo '')" in
    MINGW*|MSYS*|CYGWIN*) TOOLCHAIN_ARGS=("+stable-x86_64-pc-windows-gnu") ;;
esac

run_stage() {
    local label="$1"
    shift
    echo ""
    echo "=== [gate:rust] ${label} ==="
    echo "> cargo ${TOOLCHAIN_ARGS[*]:+${TOOLCHAIN_ARGS[*]} }$*"
    if ! cargo ${TOOLCHAIN_ARGS[@]+"${TOOLCHAIN_ARGS[@]}"} "$@"; then
        echo "✖ BLOCK ${label} — see the output above." >&2
        exit 1
    fi
    echo "✔ ${label}"
}

run_stage "clippy (-D warnings)" clippy --workspace --all-targets --manifest-path "${MANIFEST}" -- -D warnings
run_stage "rustfmt --check" fmt --all --manifest-path "${MANIFEST}" -- --check

if [[ -n "${CI:-}" && -z "${CARGO_INCREMENTAL:-}" ]]; then
    export CARGO_INCREMENTAL=0
fi
CORES="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)"
MAX_THREADS=$(( CORES > 1 ? CORES - 1 : 1 ))
if [[ "${FAST_MODE}" -eq 1 && "${MAX_THREADS}" -gt 4 ]]; then
    TEST_THREADS=4
else
    TEST_THREADS="${MAX_THREADS}"
fi

if [[ "$(uname -s 2>/dev/null || echo '')" == "Linux" ]]; then
    if command -v cargo-nextest >/dev/null 2>&1; then
        run_stage "unit tests (pure crates, cargo-nextest)" nextest run --workspace --exclude auto-refactor-core --manifest-path "${MANIFEST}" --test-threads "${TEST_THREADS}" --status-level fail
        run_stage "doctests (pure crates)" test --doc --workspace --exclude auto-refactor-core --manifest-path "${MANIFEST}"
    elif [[ "${FAST_MODE}" -eq 1 ]]; then
        run_stage "unit tests (pure crates)" test --workspace --exclude auto-refactor-core --manifest-path "${MANIFEST}" -- --test-threads="${TEST_THREADS}"
    else
        run_stage "unit tests (pure crates)" test --workspace --exclude auto-refactor-core --manifest-path "${MANIFEST}"
    fi
    run_stage "check (auto-refactor-core)" check -p auto-refactor-core --all-targets --manifest-path "${MANIFEST}"
elif command -v cargo-nextest >/dev/null 2>&1; then
    run_stage "unit tests (cargo-nextest)" nextest run --workspace --manifest-path "${MANIFEST}" --test-threads "${TEST_THREADS}" --status-level fail
    run_stage "doctests" test --doc --workspace --manifest-path "${MANIFEST}"
elif [[ "${FAST_MODE}" -eq 1 ]]; then
    run_stage "unit tests" test --workspace --manifest-path "${MANIFEST}" -- --test-threads="${TEST_THREADS}"
else
    run_stage "unit tests" test --workspace --manifest-path "${MANIFEST}"
fi

echo ""
echo "=== ALL AUTO-REFACTOR RUST GATE STAGES PASSED SUCCESSFULLY ==="
exit 0
