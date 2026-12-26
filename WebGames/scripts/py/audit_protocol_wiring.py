#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 协议四向接线完备性门禁)
# 文件路径: WebGames/scripts/py/audit_protocol_wiring.py
# 架构定位: 跨端协议与防遗漏接线静态审计 CLI 门面入口
# 依赖与触发: 触发方: audit_runner / 本地 CLI | 上游: lib.protocol_wiring_* | 下游: 控制台汇总报告与 JSON | 运行时: Python 3.10+
# 职责说明: 解析 CLI 参数、调度协议四向接线审计与对抗性自检并聚合导出公开接口
# 退出语义与设计依据: 退出码: 0=四向完备通过, 1=存在漏接或契约漂移, 2=环境或基线缺失 | 设计依据: 跨端协议单源与防遗漏接线规范
# ------------------------------------------------------------------------------
# 用法示例:
#   python scripts/py/audit_protocol_wiring.py --strict
#   python scripts/py/audit_protocol_wiring.py --json
#   python scripts/py/audit_protocol_wiring.py --self-test
# ==============================================================================
"""跨端协议目录与四向防遗漏接线静态完备性审计 CLI 入口与接口门面。"""

from __future__ import annotations
from pathlib import Path
import argparse
import json
import sys

from audit_common import ensure_utf8_stdout, resolve_repo_root
from lib.protocol_wiring_checks import run_protocol_wiring_audit
from lib.protocol_wiring_parser import (
    HANDLER_FILES,
    VALID_ACTOR_POLICIES,
    VALID_AUTH_POLICIES,
    VALID_UI_WIRING_POLICIES,
    WiringAuditReport,
    collect_protocol_symbols,
    extract_handler_actions,
    parse_catalog_endpoints,
)
from lib.protocol_wiring_selftest import run_adversarial_selftest

ensure_utf8_stdout()

ROOT: Path = resolve_repo_root()

__all__ = [
    "HANDLER_FILES",
    "VALID_ACTOR_POLICIES",
    "VALID_AUTH_POLICIES",
    "VALID_UI_WIRING_POLICIES",
    "WiringAuditReport",
    "collect_protocol_symbols",
    "extract_handler_actions",
    "parse_catalog_endpoints",
    "run_adversarial_selftest",
    "run_protocol_wiring_audit",
]


def _build_arg_parser() -> argparse.ArgumentParser:
    """构造命令行参数解析器。"""
    parser = argparse.ArgumentParser(description="WebGames 四向协议防遗漏接线静态门禁")
    parser.add_argument("--strict", action="store_true", help="严格模式：存在任何违规则退出码为 1")
    parser.add_argument("--json", action="store_true", help="输出结构化 JSON 报告")
    parser.add_argument("--verbose", action="store_true", help="打印 DEFERRED 待接线清单明细")
    parser.add_argument("--self-test", action="store_true", help="运行四类对抗漏接反证自检")
    return parser


def main() -> int:
    """CLI 主入口。"""
    args = _build_arg_parser().parse_args()
    if args.self_test:
        self_failures = run_adversarial_selftest()
        if self_failures:
            for item in self_failures:
                print(f"  ✗ [SELF-TEST] {item}")
            return 1
        print("[PASS] audit_protocol_wiring 对抗性四向缺口自检全部拦截成功")
        return 0

    report = run_protocol_wiring_audit(ROOT)
    summary_payload = {
        "passed": len(report.violations) == 0,
        "catalog_count": report.catalog_count,
        "contracts_json_count": report.contracts_json_count,
        "required_count": report.required_count,
        "deferred_count": len(report.deferred_endpoints),
        "agent_or_test_count": report.agent_or_test_count,
        "violations": report.violations,
        "deferred_endpoints": report.deferred_endpoints,
    }
    if args.json:
        print(json.dumps(summary_payload, ensure_ascii=False, indent=2))
    else:
        status_tag = "PASS" if not report.violations else "FAIL"
        print(
            f"[{status_tag}] 协议四向接线审计: Catalog={report.catalog_count} / "
            f"JSON={report.contracts_json_count} | REQUIRED={report.required_count} / "
            f"DEFERRED={len(report.deferred_endpoints)} / AGENT_TEST={report.agent_or_test_count} | "
            f"violations={len(report.violations)}"
        )
        for violation in report.violations[:20]:
            print(f"  ✗ [{violation['rule']}] {violation['target']}: {violation['message']}")
        if args.verbose and report.deferred_endpoints:
            print(f"  ℹ 暂缓前端接线清单 ({len(report.deferred_endpoints)} 项):")
            for item in report.deferred_endpoints:
                print(f"    - {item['endpoint']} -> {item['boundary']} [{item['deferred_phase']}]")

    if report.violations and args.strict:
        return 1
    return 1 if report.violations else 0


if __name__ == "__main__":
    sys.exit(main())
