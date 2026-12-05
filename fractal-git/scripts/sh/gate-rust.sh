#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 质量门禁 (Taxis · Rust 工业级门禁)
# 文件路径: fractal-git/scripts/sh/gate-rust.sh
# 架构定位: 四级 Rust 质量门禁 Runner (Linux Bash)，与 gate-rust.ps1 保持同构
# 依赖与触发: 触发方: 本地 CLI / CI / 预推送 | 上游: cargo (rustfmt/clippy/test) 与零分配扫描器 | 下游: 控制台门禁结论 | 运行时: Bash 4+
# 职责说明: 依次执行 rustfmt 格式检查、clippy -D warnings 静态审计、零分配边界扫描与全量回归测试
# 退出语义与设计依据: 退出码: 0=四级全通过, 1=存在阻断违规或工具链缺失, 2=用法错误 | 设计依据: AGENTS.md Rust 工业级公理
# ------------------------------------------------------------------------------
# 用法示例:
#   bash fractal-git/scripts/sh/gate-rust.sh
#   bash fractal-git/scripts/sh/gate-rust.sh --fast
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

FAST_MODE=0
for arg in "$@"; do
    case "$arg" in
        --fast|-f|-Fast) FAST_MODE=1 ;;
        --help|-h|-Help)
            echo "用法: bash fractal-git/scripts/sh/gate-rust.sh [选项]"
            echo "选项:"
            echo "  --fast, -f, -Fast   限制测试线程数以缩短本地回归耗时"
            echo "  --help, -h, -Help   显示此帮助信息"
            exit 0
            ;;
        *)
            echo "BLOCK  未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

echo "================================================================="
echo "  Fractal Git Rust Industrial Quality Gate (Linux/WSL)"
echo "================================================================="

cd "${PROJECT_ROOT}" || exit 1

if ! command -v cargo >/dev/null 2>&1; then
    # 缺少原生工具链时不得静默放行：未执行审查与审查通过必须可区分 (GUARD-SYS-001)。
    echo "BLOCK  cargo 工具链缺失，Rust 质量门禁无法执行。" >&2
    exit 1
fi

MANIFEST="${PROJECT_ROOT}/Cargo.toml"

# 格式检查 (rustfmt)
echo ""
echo "=== [gate:rust 1/4] Code Formatting Check (rustfmt --check) ==="
cargo fmt --all --manifest-path "${MANIFEST}" -- --check
echo "✔ rustfmt clean."

# 静态检查 (clippy -D warnings)
echo ""
echo "=== [gate:rust 2/4] Linter & Static Audit (clippy -D warnings) ==="
cargo clippy --workspace --all-targets --features "dev-ops,testing" --manifest-path "${MANIFEST}" -- -D warnings
echo "✔ clippy clean with zero warnings."

# 零分配与并发边界扫描（纯 Rust 原生内核自审）
echo ""
echo "=== [gate:rust 3/4] Native Topology & Zero-Allocation Boundary Scanner ==="
cargo run --quiet --manifest-path "${MANIFEST}" --features dev-ops --bin taxis-dev -- audit kernel --topology --boundary --project-root "${PROJECT_ROOT}"

# 单元与集成测试 (优先使用 cargo-nextest 并发加速 + doctest 补齐)
echo ""
echo "=== [gate:rust 4/4] Multi-Crate Regression Tests ==="
if [[ -n "${CI:-}" && -z "${CARGO_INCREMENTAL:-}" ]]; then
    export CARGO_INCREMENTAL=0
fi
CORES="$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 2)"
TEST_THREADS=$(( CORES > 1 ? CORES - 1 : 1 ))
if command -v cargo-nextest >/dev/null 2>&1; then
    echo "  -> Using cargo-nextest (--test-threads=${TEST_THREADS}) + cargo test --doc"
    cargo nextest run --workspace --features "dev-ops,testing" --manifest-path "${MANIFEST}" --test-threads "${TEST_THREADS}" --status-level fail
    cargo test --doc --workspace --features "dev-ops,testing" --manifest-path "${MANIFEST}"
elif [[ "${FAST_MODE}" -eq 1 ]]; then
    cargo test --workspace --features "dev-ops,testing" --manifest-path "${MANIFEST}" -- --test-threads="${TEST_THREADS}"
else
    cargo test --workspace --features "dev-ops,testing" --manifest-path "${MANIFEST}"
fi
echo "✔ All kernel subsystem unit and integration tests passed."

echo ""
echo "=== ALL FRACTAL GIT RUST GATE STAGES PASSED SUCCESSFULLY ==="
exit 0
