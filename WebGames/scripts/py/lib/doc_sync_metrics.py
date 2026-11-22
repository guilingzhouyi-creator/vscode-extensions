#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 文档度量指标解析器)
# 文件路径: WebGames/scripts/py/lib/doc_sync_metrics.py
# 架构定位: 声明式文档静态与动态指标计算器 (Doc Sync Metrics Resolvers)
# 依赖与触发: 触发方: doc_sync_engine.py | 上游: domains.json, test_registry.gd, audit_runner.py | 下游: 同步指标缓存 | 运行时: Python 3.10+
# 职责说明: 从源码目录、领域清单、测试注册表与门禁任务表计算 WG-SYNC 权威指标，与扫描更新引擎解耦。
# 退出语义与设计依据: 纯只读计算模块，返回明确整型或 None | 设计依据: 配置驱动单源真值与模块化单一职责契约
# ------------------------------------------------------------------------------
# 用法示例:
#   from lib.doc_sync_metrics import resolve_metric_value, resolve_all_declared_metrics
# ==============================================================================
"""WebGames 文档同步指标静态与动态解析器集合。"""

from __future__ import annotations

from pathlib import Path
from typing import Any
import ast
import json
import re


def _count_glob_files(webgames_root: Path, pattern: str) -> int:
    """统计满足给定相对 glob 模式的文件总数。"""
    return sum(1 for item in webgames_root.glob(pattern) if item.is_file())


def _count_subdirs(webgames_root: Path, rel_path: str) -> int:
    """统计目标目录下的直接子目录数。"""
    target_dir = webgames_root / rel_path
    if not target_dir.is_dir():
        return -1
    return sum(1 for entry in target_dir.iterdir() if entry.is_dir())


def _resolve_domains_json_counts(webgames_root: Path) -> dict[str, int]:
    """依据 domains.json 已登记 id 与 backend/domains 物理目录的差集精确计算业务域与豁免域指标。"""
    domains_file = webgames_root / "config" / "infrastructure" / "domains.json"
    domains_dir = webgames_root / "backend" / "domains"
    if not domains_file.is_file() or not domains_dir.is_dir():
        return {"biz_count": -1, "exempt_count": -1, "biz_gd_count": -1, "exempt_gd_count": -1}

    payload: dict[str, Any] = json.loads(domains_file.read_text(encoding="utf-8"))
    raw_domains: list[Any] = payload.get("domains", []) if isinstance(payload.get("domains"), list) else []
    registered_ids = {str(entry.get("id", "")).strip() for entry in raw_domains if isinstance(entry, dict) and str(entry.get("id", "")).strip()}

    physical_dirs = [entry for entry in domains_dir.iterdir() if entry.is_dir()]
    biz_dirs = [entry for entry in physical_dirs if entry.name in registered_ids]
    exempt_dirs = [entry for entry in physical_dirs if entry.name not in registered_ids]

    biz_gd = sum(sum(1 for gd in d.rglob("*.gd") if gd.is_file()) for d in biz_dirs)
    exempt_gd = sum(sum(1 for gd in d.rglob("*.gd") if gd.is_file()) for d in exempt_dirs)
    return {
        "biz_count": len(raw_domains),
        "exempt_count": len(exempt_dirs),
        "biz_gd_count": biz_gd,
        "exempt_gd_count": exempt_gd,
    }


def _count_array_tokens(block_body: str) -> int:
    """统计 GDScript return [...] 块中非注释数组项数量。"""
    total = 0
    for raw_line in block_body.splitlines():
        code_part = raw_line.split("#", 1)[0].strip()
        if not code_part:
            continue
        for token in code_part.split(","):
            if token.strip():
                total += 1
    return total


def _resolve_test_registry_counts(webgames_root: Path) -> dict[str, int]:
    """静态解析 tests/test_registry.gd 中已登记的测试套件计数。"""
    registry_path = webgames_root / "tests" / "test_registry.gd"
    if not registry_path.is_file():
        return {"backend": -1, "frontend": -1, "total": -1}
    text = registry_path.read_text(encoding="utf-8")
    backend_match = re.search(r"static func get_all_test_classes.*?return \[(.*?)\]", text, re.S)
    frontend_match = re.search(r"static func get_frontend_test_classes.*?return \[(.*?)\]", text, re.S)
    if not backend_match or not frontend_match:
        return {"backend": -1, "frontend": -1, "total": -1}
    backend_count = _count_array_tokens(backend_match.group(1))
    frontend_count = _count_array_tokens(frontend_match.group(1))
    return {
        "backend": backend_count,
        "frontend": frontend_count,
        "total": backend_count + frontend_count,
    }


def _extract_kwarg_group(call_node: ast.Call) -> str:
    """提取 AuditTask(...) 调用里的 group 关键字参数字面值，默认 audit。"""
    for kw in call_node.keywords:
        if kw.arg == "group" and isinstance(kw.value, ast.Constant) and isinstance(kw.value.value, str):
            return kw.value.value
    return "audit"


def _resolve_audit_task_count(webgames_root: Path, target_group: str) -> int:
    """使用 AST 解析 scripts/py/audit_runner.py 的 AUDIT_TASKS 目标分组任务数。"""
    runner_path = webgames_root / "scripts" / "py" / "audit_runner.py"
    if not runner_path.is_file():
        return -1
    tree = ast.parse(runner_path.read_text(encoding="utf-8"), filename=str(runner_path))
    for node in tree.body:
        targets: list[ast.expr] = []
        value_node: ast.expr | None = None
        if isinstance(node, ast.AnnAssign) and isinstance(node.target, ast.Name):
            targets = [node.target]
            value_node = node.value
        elif isinstance(node, ast.Assign):
            targets = node.targets
            value_node = node.value
        if any(isinstance(t, ast.Name) and t.id == "AUDIT_TASKS" for t in targets) and isinstance(value_node, ast.List):
            return sum(
                1
                for elt in value_node.elts
                if isinstance(elt, ast.Call) and _extract_kwarg_group(elt) == target_group
            )
    return -1


def _dispatch_static_resolver(webgames_root: Path, resolver: str, spec: dict[str, Any]) -> int | None:
    """分发静态指标计算器。"""
    if resolver == "glob_count":
        return _count_glob_files(webgames_root, str(spec.get("pattern", "")))
    if resolver == "subdir_count":
        return _count_subdirs(webgames_root, str(spec.get("path", "")))
    if resolver == "domains_json_metric":
        return _resolve_domains_json_counts(webgames_root).get(str(spec.get("field", "")))
    if resolver == "test_registry_metric":
        return _resolve_test_registry_counts(webgames_root).get(str(spec.get("field", "")))
    if resolver == "audit_task_count":
        return _resolve_audit_task_count(webgames_root, str(spec.get("group", "audit")))
    return None


def resolve_metric_value(webgames_root: Path, rules: dict[str, Any], metric_id: str, cache: dict[str, int]) -> int | None:
    """按规则表与动态前缀映射解析单个指标值，未知指标返回 None。"""
    if metric_id in cache:
        return cache[metric_id]

    metrics_map: dict[str, Any] = rules.get("metrics", {}) if isinstance(rules.get("metrics"), dict) else {}
    if metric_id in metrics_map:
        spec: dict[str, Any] = metrics_map[metric_id]
        resolver = str(spec.get("resolver", ""))
        resolved = _dispatch_static_resolver(webgames_root, resolver, spec)
        if resolved is not None:
            cache[metric_id] = resolved
        return resolved

    if metric_id.startswith("domain_gd:"):
        domain_name = metric_id[len("domain_gd:"):].strip()
        if not domain_name or "/" in domain_name or "\\" in domain_name or ".." in domain_name:
            return None
        domain_dir = webgames_root / "backend" / "domains" / domain_name
        if not domain_dir.is_dir():
            return None
        count = sum(1 for item in domain_dir.rglob("*.gd") if item.is_file())
        cache[metric_id] = count
        return count

    return None


def resolve_all_declared_metrics(webgames_root: Path, rules: dict[str, Any]) -> tuple[dict[str, int], list[str]]:
    """计算 rules['metrics'] 中全部已声明静态指标。"""
    cache: dict[str, int] = {}
    errors: list[str] = []
    metrics_map: dict[str, Any] = rules.get("metrics", {}) if isinstance(rules.get("metrics"), dict) else {}
    for metric_id in sorted(metrics_map.keys()):
        val = resolve_metric_value(webgames_root, rules, metric_id, cache)
        if val is None or val < 0:
            errors.append(f"无法解析指标: {metric_id} -> {val}")
    return cache, errors
