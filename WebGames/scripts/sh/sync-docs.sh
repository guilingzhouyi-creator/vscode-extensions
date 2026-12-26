#!/usr/bin/env bash
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 文档度量自动同步)
# 文件路径: WebGames/scripts/sh/sync-docs.sh
# 架构定位: 文档数值同步 Runner (Linux Bash)
# 依赖与触发: 触发方: 本地 CLI / CI 维护脚本 | 上游: scripts/py/sync_docs.py | 下游: README.md / docs/源码文档/** | 运行时: Bash 4+
# 职责说明: 自动计算仓库源码与注册表实时计数，写回或核验文档内 WG-SYNC 区块（与 sync-docs.ps1 同构双实现）
# 退出语义与设计依据: 退出码: 0=同步/核验通过, 1=存在漂移或自检失败, 2=用法/环境异常 | 设计依据: AGENTS.md 脚本双实现同构与文档单源真值契约
# ------------------------------------------------------------------------------
# 用法示例:
#   bash scripts/sh/sync-docs.sh --apply
#   bash scripts/sh/sync-docs.sh --check
#   bash scripts/sh/sync-docs.sh --list
#   bash scripts/sh/sync-docs.sh --self-test
# ==============================================================================
set -uo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && { pwd -W 2>/dev/null || pwd; })"

PY=""
for C in python3 python; do
  if command -v "$C" >/dev/null 2>&1; then
    PY="$C"
    break
  fi
done
if [[ -z "$PY" ]]; then
  echo "【sync-docs】python3/python 缺失"
  exit 2
fi

PY_ARGS=()
for arg in "$@"; do
  case "$arg" in
    --apply) PY_ARGS+=("--apply") ;;
    --check) PY_ARGS+=("--check") ;;
    --json) PY_ARGS+=("--json") ;;
    --list) PY_ARGS+=("--list") ;;
    --self-test) PY_ARGS+=("--self-test") ;;
    --help|-h)
      echo "用法: bash scripts/sh/sync-docs.sh [--apply|--check|--json|--list|--self-test]"
      exit 0 ;;
    *)
      echo "【sync-docs】未知参数: $arg"
      exit 2 ;;
  esac
done

cd "$ROOT_DIR" || { echo "【sync-docs】无法进入工作目录: $ROOT_DIR"; exit 2; }
if [[ "${#PY_ARGS[@]}" -gt 0 ]]; then
  "$PY" -X utf8 scripts/py/sync_docs.py "${PY_ARGS[@]}"
else
  "$PY" -X utf8 scripts/py/sync_docs.py
fi
exit $?
