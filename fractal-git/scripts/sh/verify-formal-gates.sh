#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 工程效能与形式化验证门禁 (Tooling · Taxis Formal Verification Wrapper)
# 文件路径: fractal-git/scripts/sh/verify-formal-gates.sh
# 架构定位: 兼容入口，转发至顶层 scripts/sh/verify-formal.sh --scope fractal-git
# 退出语义与设计依据: 退出码: 0=全部选定阶段通过; 非0=失败或缺少必选工具
# ==============================================================================
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
REPO_ROOT="$(cd "$PROJECT_ROOT/.." && pwd)"
TARGET_RUNNER="$REPO_ROOT/scripts/sh/verify-formal.sh"

if [[ ! -f "$TARGET_RUNNER" ]]; then
    echo "Missing centralized formal runner: $TARGET_RUNNER" >&2
    exit 1
fi

ARGS=("--scope" "fractal-git")
while [[ $# -gt 0 ]]; do
    case "$1" in
        --profile) ARGS+=("--profile" "${2:-}"); shift 2 ;;
        --only) ARGS+=("--only" "${2:-}"); shift 2 ;;
        --skip-miri) ARGS+=("--skip-miri"); shift ;;
        --skip-kani) ARGS+=("--skip-kani"); shift ;;
        --doctor) ARGS+=("--doctor"); shift ;;
        --json) ARGS+=("--json"); shift ;;
        --help|-h) ARGS+=("--help"); shift ;;
        *) echo "Unknown option: $1" >&2; exit 1 ;;
    esac
done

exec bash "$TARGET_RUNNER" "${ARGS[@]}"
