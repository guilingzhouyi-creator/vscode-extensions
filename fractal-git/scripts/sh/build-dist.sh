#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 构建与分发工具链 (Taxis · 双轨发行产物打包)
# 文件路径: fractal-git/scripts/sh/build-dist.sh
# 架构定位: 输出 release-compact 含 AST 版 (taxis-ast) 与无 AST 全特性版 (taxis-slim)
# 依赖与触发: 触发方: 本地 CLI / CI | 上游: Cargo.toml | 下游: target/dist/ | 运行时: Bash 4+
# 职责说明: 编译打包两个剔除 bench 与 Debug 符号的正式发行版，并自检 build_features 矩阵
# 退出语义与设计依据: 退出码: 0=成功, 1=构建失败, 2=用法错误 | 与 scripts/ps1/build-dist.ps1 同构
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
MANIFEST_PATH="${PROJECT_ROOT}/Cargo.toml"
TARGET_ROOT="${CARGO_TARGET_DIR:-${PROJECT_ROOT}/target}"
DIST_DIR="${TARGET_ROOT}/dist"
COMPACT_BIN="${TARGET_ROOT}/release-compact/taxis"

VARIANT="all"
SKIP_VERIFY=0
for arg in "$@"; do
    case "$arg" in
        --ast) VARIANT="ast" ;;
        --slim) VARIANT="slim" ;;
        --all) VARIANT="all" ;;
        --skip-verify|-SkipVerify) SKIP_VERIFY=1 ;;
        --help|-h)
            echo "用法: bash fractal-git/scripts/sh/build-dist.sh [--all|--ast|--slim] [--skip-verify]"
            exit 0
            ;;
        *)
            echo "BLOCK 未知参数: $arg" >&2
            exit 2
            ;;
    esac
done

mkdir -p "${DIST_DIR}"

build_variant() {
    local features="$1"
    local out_name="$2"
    echo "Building [${features}] -> target/dist/${out_name} ..."
    cargo build --manifest-path "${MANIFEST_PATH}" --profile release-compact --no-default-features --features "${features}" --bin taxis
    local dest="${DIST_DIR}/${out_name}"
    cp -f "${COMPACT_BIN}" "${dest}"
    chmod +x "${dest}"
    local bytes
    bytes="$(wc -c < "${dest}" | tr -d ' ')"
    local feat_line
    feat_line="$("${dest}" --version | grep "build_features:" || true)"
    if [[ "${feat_line}" != *"profile=release"* || "${feat_line}" != *"bench=false"* ]]; then
        echo "BLOCK Release hygiene gate failed for ${out_name}: expected profile=release and bench=false, got '${feat_line}'" >&2
        exit 1
    fi
    if "${dest}" bench >/dev/null 2>&1; then
        echo "BLOCK Release hygiene gate failed for ${out_name}: 'bench' subcommand succeeded" >&2
        exit 1
    fi
    local marker
    for marker in TaxisBenchmarkSuite generate_monorepo_trees generate_diamond_dag E2eBenchmarkRunner test_support; do
        if grep -F -a -q "${marker}" "${dest}"; then
            echo "BLOCK Release hygiene gate failed for ${out_name}: forbidden test/bench symbol '${marker}' found in binary" >&2
            exit 1
        fi
    done
    echo "  PASS ${out_name} (${bytes} bytes) | ${feat_line} | hygiene=PASS"
}

if [[ "${VARIANT}" == "all" || "${VARIANT}" == "ast" ]]; then
    build_variant "dist-ast" "taxis-ast"
fi
if [[ "${VARIANT}" == "all" || "${VARIANT}" == "slim" ]]; then
    build_variant "dist-slim" "taxis-slim"
fi
if [[ "${VARIANT}" == "all" ]]; then
    for legacy_name in taxis taxis.d; do
        legacy_dist_path="${DIST_DIR}/${legacy_name}"
        if [[ -e "${legacy_dist_path}" ]]; then
            rm -f "${legacy_dist_path}"
        fi
    done
fi
if [[ "${SKIP_VERIFY}" -eq 0 ]]; then
    echo "Running stripped binary & volume audit (taxis-dev verify-prod) ..."
    cargo run --quiet --release --manifest-path "${MANIFEST_PATH}" --features dev-ops --bin taxis-dev -- verify-prod --dist-dir "${DIST_DIR}" --project-root "${PROJECT_ROOT}"
fi
