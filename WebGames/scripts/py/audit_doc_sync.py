#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 文档度量防漂移门禁)
# 文件路径: WebGames/scripts/py/audit_doc_sync.py
# 架构定位: 固定文档数字区块防漂移静态门禁 (Doc Metrics Sync Audit Gate)
# 依赖与触发: 触发方: audit_runner.py / 本地 CLI | 上游: doc_sync_engine.py, doc_sync_rules.json | 下游: 门禁报告 | 运行时: Python 3.10+
# 职责说明: 在只读门禁模式下核验全部 WG-SYNC 区块与代码真值零漂移，并运行隔离夹具自检防止检测逻辑静默失效。
# 退出语义与设计依据: 退出码: 0=零漂移且自检通过, 1=存在未同步漂移或自检失败 | 设计依据: AGENTS.md 配置与文档单源一致性门禁
# ------------------------------------------------------------------------------
# 用法示例:
#   python scripts/py/audit_doc_sync.py --check
#   python scripts/py/audit_doc_sync.py --json
# ==============================================================================
"""WebGames 文档数字与固定区块防漂移只读门禁脚本。"""

from __future__ import annotations

from dataclasses import asdict
import argparse
import json

from audit_common import ensure_utf8_stdout, resolve_repo_root
from lib.doc_sync_engine import run_doc_sync, run_self_test

ensure_utf8_stdout()


def main() -> int:
    """只读执行 WG-SYNC 漂移核验与内建夹具自检。"""
    parser = argparse.ArgumentParser(description="WebGames WG-SYNC 文档数值防漂移门禁")
    parser.add_argument("--check", action="store_true", help="以只读门禁模式核验全量 WG-SYNC 区块（默认）")
    parser.add_argument("--json", action="store_true", help="输出结构化 JSON 诊断报告")
    args = parser.parse_args()

    root = resolve_repo_root()
    selftest_failures = run_self_test(root)
    summary = run_doc_sync(root, apply=False)
    passed = summary.ok and not selftest_failures

    if args.json:
        payload = {
            "ok": passed,
            "scanned_files": summary.scanned_files,
            "matched_regions": summary.matched_regions,
            "drift_count": len(summary.drifts),
            "drifts": [asdict(item) for item in summary.drifts],
            "errors": summary.errors,
            "selftest_failures": selftest_failures,
        }
        print(json.dumps(payload, ensure_ascii=False, indent=2))
        return 0 if passed else 1

    if selftest_failures:
        for failure in selftest_failures:
            print(f"✗ [self-test] {failure}")
    for err in summary.errors:
        print(f"✗ [error] {err}")
    for drift in summary.drifts:
        print(f"✗ {drift.file}:{drift.line} [{drift.kind}] {drift.metric_id}: expected={drift.expected!r} actual={drift.actual!r}")

    if passed:
        print(f"【audit-doc-sync】通过：{summary.scanned_files} 份文档 {summary.matched_regions} 处 WG-SYNC 区块零漂移")
        return 0

    print("【audit-doc-sync】未通过：检测到文档数值漂移，请运行 pwsh scripts/ps1/sync-docs.ps1 -Apply")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
