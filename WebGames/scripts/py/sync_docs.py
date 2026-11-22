#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 文档度量自动同步)
# 文件路径: WebGames/scripts/py/sync_docs.py
# 架构定位: WebGames 固定文档数值自动写回与校验 CLI 入口 (Doc Sync CLI)
# 依赖与触发: 触发方: sync-docs.ps1 / sync-docs.sh / 本地 CLI | 上游: doc_sync_engine.py | 下游: README.md / docs/源码文档/** | 运行时: Python 3.10+
# 职责说明: 从源码目录、配置清单与注册表计算权威计数，对 WG-SYNC 标记区块执行原位写回、零漂移核验或合成夹具自检。
# 退出语义与设计依据: 退出码: 0=同步/核验通过, 1=发现漂移或自检失败, 2=用法/IO异常 | 设计依据: AGENTS.md 单源真值与自动度量同步契约
# ------------------------------------------------------------------------------
# 用法示例:
#   python scripts/py/sync_docs.py --apply
#   python scripts/py/sync_docs.py --check
#   python scripts/py/sync_docs.py --list
#   python scripts/py/sync_docs.py --self-test
# ==============================================================================
"""WebGames 文档数值区块自动更新与校验命令行工具。"""

from __future__ import annotations

from dataclasses import asdict
import argparse
import json
import sys

from audit_common import ensure_utf8_stdout, resolve_repo_root
from lib.doc_sync_engine import DocSyncSummary, load_sync_rules, resolve_all_declared_metrics, run_doc_sync, run_self_test

ensure_utf8_stdout()


def _format_json_report(summary: DocSyncSummary, apply: bool) -> dict[str, object]:
    """构造可机器消费的结构化同步结果字典。"""
    return {
        "mode": "apply" if apply else "check",
        "ok": summary.ok,
        "scanned_files": summary.scanned_files,
        "matched_regions": summary.matched_regions,
        "updated_files": summary.updated_files,
        "drift_count": len(summary.drifts),
        "drifts": [asdict(item) for item in summary.drifts],
        "errors": summary.errors,
        "metrics": summary.metrics,
    }


def main() -> int:
    """解析参数并分发同步、校验、列表或自检模式。"""
    parser = argparse.ArgumentParser(description="WebGames 文档固定位置数字区块自动同步工具")
    parser.add_argument("--apply", action="store_true", help="将 WG-SYNC 区块原位写回最新权威数值")
    parser.add_argument("--check", action="store_true", help="仅检查 WG-SYNC 区块是否存在漂移（默认行为）")
    parser.add_argument("--json", action="store_true", help="输出结构化 JSON 报告")
    parser.add_argument("--list", action="store_true", help="列出全部已声明静态指标及其当前计算值")
    parser.add_argument("--self-test", action="store_true", help="运行隔离合成夹具自检，验证漂移与异常标记拦截")
    args = parser.parse_args()

    if args.apply and args.check:
        print("用法错误: --apply 与 --check 不可同时指定", file=sys.stderr)
        return 2

    root = resolve_repo_root()

    if args.self_test:
        failures = run_self_test(root)
        if args.json:
            print(json.dumps({"ok": not failures, "failures": failures}, ensure_ascii=False, indent=2))
        elif failures:
            for item in failures:
                print(f"✗ [self-test] {item}")
        else:
            print("【sync-docs】自检通过（漂移检测 / 自动写回 / 异常标记 / 动态域计数）")
        return 1 if failures else 0

    if args.list:
        rules = load_sync_rules(root)
        metrics, errors = resolve_all_declared_metrics(root, rules)
        if args.json:
            print(json.dumps({"metrics": metrics, "errors": errors}, ensure_ascii=False, indent=2))
        else:
            for metric_id, val in metrics.items():
                print(f"  {metric_id} = {val}")
            for err in errors:
                print(f"  ✗ {err}")
        return 1 if errors else 0

    apply_mode = bool(args.apply)
    summary = run_doc_sync(root, apply=apply_mode)

    if args.json:
        print(json.dumps(_format_json_report(summary, apply_mode), ensure_ascii=False, indent=2))
        return 0 if summary.ok else 1

    if summary.errors:
        for err in summary.errors:
            print(f"✗ [error] {err}")

    if summary.drifts:
        for drift in summary.drifts:
            print(f"✗ {drift.file}:{drift.line} [{drift.kind}] {drift.metric_id}: expected={drift.expected!r} actual={drift.actual!r}")
        print(f"【sync-docs】发现 {len(summary.drifts)} 处漂移或结构异常（运行 --apply 自动刷新）")
        return 1

    if apply_mode:
        print(
            f"【sync-docs】已扫描 {summary.scanned_files} 份文档、校验 {summary.matched_regions} 处 WG-SYNC 区块，"
            f"更新 {len(summary.updated_files)} 份文件"
        )
        for rel_file in summary.updated_files:
            print(f"  ✔ {rel_file}")
    else:
        print(f"【sync-docs】通过：{summary.scanned_files} 份文档中 {summary.matched_regions} 处 WG-SYNC 区块与源码 100% 一致")
    return 0 if summary.ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
