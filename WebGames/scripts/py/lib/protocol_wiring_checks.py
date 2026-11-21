#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 协议四向一致性校验引擎)
# 文件路径: WebGames/scripts/py/lib/protocol_wiring_checks.py
# 架构定位: 跨端协议目录、配置白名单、前端边界与视图消费四向交叉核验器
# 依赖与触发: 触发方: audit_protocol_wiring.py | 上游: protocol_wiring_parser | 下游: WiringAuditReport | 运行时: Python 3.10+
# 职责说明: 执行 Catalog-JSON-Handler 对齐、core.json 白名单校验、ServiceContainer 边界对称检查及视图调用追踪
# 退出语义与设计依据: 工具库模块，无进程退出码 | 设计依据: 跨端协议防遗漏接线四向完备性不变量
# ------------------------------------------------------------------------------
# 用法示例:
#   from lib.protocol_wiring_checks import run_protocol_wiring_audit
# ==============================================================================
"""协议四向接线一致性交叉核验引擎。"""

from __future__ import annotations
from pathlib import Path
from typing import Any
import re

from lib.protocol_wiring_parser import (
    VALID_ACTOR_POLICIES,
    VALID_AUTH_POLICIES,
    VALID_UI_WIRING_POLICIES,
    WiringAuditReport,
    camel_to_snake,
    collect_protocol_symbols,
    collect_wildcard_handler_domains,
    extract_handler_actions,
    load_json_dict,
    parse_catalog_endpoints,
    strip_gd_comments,
)

_FUNC_DEF_RE = re.compile(r"^\s*(?:static\s+)?func\s+([a-z][a-z0-9_]*)\s*\(", re.MULTILINE)
_CONTAINER_ACCESSOR_RE = re.compile(
    r"^\s*func\s+([a-z][a-z0-9_]*)\s*\(\s*\)\s*->\s*(I[A-Za-z0-9]+)\s*:",
    re.MULTILINE,
)


def _add_set_diff_violations(
    report: WiringAuditReport,
    rule_id: str,
    target_builder: Any,
    missing_items: set[str] | set[tuple[str, str]],
    msg_template: str,
) -> None:
    """将集合差集中缺失项批量写入审计报告，避免重复循环逻辑。"""
    for item in sorted(missing_items):
        target = target_builder(item) if callable(target_builder) else target_builder
        label = f"{item[0]}:{item[1]}" if isinstance(item, tuple) else item
        report.add_violation(rule_id, target, msg_template.format(item=label))


def _check_catalog_and_handlers(
    root: Path,
    symbols: dict[str, str],
    catalog_list: list[dict[str, str]],
    contracts_data: dict[str, Any],
    report: WiringAuditReport,
) -> dict[tuple[str, str], dict[str, str]]:
    """校验 Check 1：Catalog 与 contracts.json 及后端处理器双向对齐。"""
    catalog_map: dict[tuple[str, str], dict[str, str]] = {}
    for entry in catalog_list:
        key = (entry["domain"], entry["action_type"])
        target = f"{key[0]}:{key[1]}"
        if key in catalog_map:
            report.add_violation("CATALOG-DUPLICATE-ENDPOINT", target, "BackendProtocolCatalog 存在重复端点注册")
        catalog_map[key] = entry
        if entry["auth_policy"] not in VALID_AUTH_POLICIES:
            report.add_violation("CATALOG-INVALID-AUTH", target, f"非法 auth_policy: {entry['auth_policy']}")
        if entry["actor_policy"] not in VALID_ACTOR_POLICIES:
            report.add_violation("CATALOG-INVALID-ACTOR", target, f"非法 actor_policy: {entry['actor_policy']}")
        policy = entry["ui_wiring_policy"]
        if policy not in VALID_UI_WIRING_POLICIES:
            report.add_violation("CATALOG-INVALID-UI-POLICY", target, f"非法 ui_wiring_policy: {policy}")
        elif policy == "DEFERRED" and not entry["deferred_phase"]:
            report.add_violation("CATALOG-DEFERRED-NO-PHASE", target, "DEFERRED 端点必须声明 deferred_phase")

    json_endpoints = contracts_data.get("endpoints", [])
    if not isinstance(json_endpoints, list) or not json_endpoints:
        report.add_violation("CONTRACTS-MISSING-ENDPOINTS", "config/infrastructure/contracts.json", "contracts.json 缺少非空 endpoints 注册数组")
        return catalog_map

    json_map: dict[tuple[str, str], dict[str, Any]] = {}
    for row in json_endpoints:
        if isinstance(row, dict):
            json_map[(str(row.get("domain", "")), str(row.get("action_type", "")))] = row
    report.contracts_json_count = len(json_map)

    key_target = lambda k: f"{k[0]}:{k[1]}"
    _add_set_diff_violations(report, "CONTRACTS-ENDPOINT-MISSING", key_target, set(catalog_map) - set(json_map), "BackendProtocolCatalog 端点未登记至 contracts.json")
    _add_set_diff_violations(report, "CATALOG-ENDPOINT-MISSING", key_target, set(json_map) - set(catalog_map), "contracts.json 端点未登记至 BackendProtocolCatalog")

    compare_fields = ("link_id", "auth_policy", "actor_policy", "boundary_service", "boundary_method", "ui_wiring_policy", "deferred_phase")
    for key in sorted(set(catalog_map) & set(json_map)):
        for field_name in compare_fields:
            cat_val = catalog_map[key].get(field_name, "")
            json_val = str(json_map[key].get(field_name, ""))
            if cat_val != json_val:
                report.add_violation("CATALOG-CONTRACTS-DRIFT", key_target(key), f"字段 {field_name} 不一致: Catalog={cat_val!r} vs contracts.json={json_val!r}")

    catalog_actions = {key[1] for key in catalog_map}
    all_handler_actions: set[str] = set()
    for rel_path, actions in extract_handler_actions(root, symbols).items():
        all_handler_actions.update(actions)
        _add_set_diff_violations(report, "HANDLER-UNDECLARED-ENDPOINT", rel_path, actions - catalog_actions, "后端处理器实现了未在 Catalog 登记的协议动作: {item}")

    wildcard_domains = collect_wildcard_handler_domains(root)
    unhandled = {key for key in catalog_map if key[1] != "AGENT_ACTION" and key[0] not in wildcard_domains and key[1] not in all_handler_actions}
    _add_set_diff_violations(report, "CATALOG-UNHANDLED-ENDPOINT", key_target, unhandled, "Catalog 已登记端点未在任何后端处理器中找到分支实现")
    return catalog_map


def _check_config_whitelists(
    root: Path,
    catalog_map: dict[tuple[str, str], dict[str, str]],
    report: WiringAuditReport,
) -> None:
    """校验 Check 2：Catalog 策略与 core.json 白名单配置严格对齐。"""
    core_cfg_rel = "config/domains/world_state/core.json"
    core_cfg = load_json_dict(root / "config" / "domains" / "world_state" / "core.json")
    if not core_cfg:
        report.add_violation("CONFIG-CORE-MISSING", core_cfg_rel, "无法读取核心世界状态配置文件")
        return

    esc_cfg = {str(item) for item in core_cfg.get("esc_menu", {}).get("allowed_actions", [])}
    esc_cat = {key[1] for key in catalog_map if key[1].startswith("ESC_")}
    _add_set_diff_violations(report, "CONFIG-ESC-ACTION-MISSING", core_cfg_rel, esc_cat - esc_cfg, "esc_menu.allowed_actions 漏配 ESC 动作: {item}")
    _add_set_diff_violations(report, "CONFIG-ESC-ACTION-UNDECLARED", core_cfg_rel, esc_cfg - esc_cat, "esc_menu.allowed_actions 存在未在 Catalog 声明的动作: {item}")

    anon_cfg = {str(item) for item in core_cfg.get("dispatcher", {}).get("anonymous_allowed_actions", [])}
    anon_cat = {key[1] for key, entry in catalog_map.items() if entry["auth_policy"] == "ANONYMOUS_ALLOWED"}
    _add_set_diff_violations(report, "CONFIG-ANON-ACTION-MISSING", core_cfg_rel, anon_cat - anon_cfg, "dispatcher.anonymous_allowed_actions 漏配匿名放行动作: {item}")
    _add_set_diff_violations(report, "CONFIG-ANON-POLICY-DRIFT", core_cfg_rel, anon_cfg - anon_cat, "anonymous_allowed_actions 放行了未标定 ANONYMOUS_ALLOWED 的动作: {item}")


def _check_boundary_contracts(
    root: Path,
    catalog_map: dict[tuple[str, str], dict[str, str]],
    report: WiringAuditReport,
) -> dict[str, set[str]]:
    """校验 Check 3：每个端点在 ServiceContainer / I* / Real* / Mock* 四端对等存在。"""
    container_path = root / "frontend" / "domain_boundary" / "service_container.gd"
    accessor_to_iface: dict[str, str] = {}
    if container_path.is_file():
        stripped = strip_gd_comments(container_path.read_text(encoding="utf-8"))
        for match in _CONTAINER_ACCESSOR_RE.finditer(stripped):
            accessor_to_iface[match.group(1)] = match.group(2)

    methods_cache: dict[Path, set[str]] = {}

    def _get_methods(path: Path) -> set[str]:
        if path not in methods_cache:
            if not path.is_file():
                methods_cache[path] = set()
            else:
                text = strip_gd_comments(path.read_text(encoding="utf-8"))
                methods_cache[path] = set(_FUNC_DEF_RE.findall(text))
        return methods_cache[path]

    service_required_methods: dict[str, set[str]] = {}
    for key in sorted(catalog_map):
        entry = catalog_map[key]
        svc = entry["boundary_service"]
        method = entry["boundary_method"]
        if not svc and not method:
            continue
        if svc not in accessor_to_iface:
            report.add_violation(
                "BOUNDARY-CONTAINER-MISSING",
                f"{key[0]}:{key[1]}",
                f"ServiceContainer 未声明强类型访问器: {svc}()",
            )
            continue
        iface_name = accessor_to_iface[svc]
        snake_base = camel_to_snake(iface_name)
        iface_path = root / "frontend" / "domain_boundary" / "interfaces" / f"i_{snake_base}_service.gd"
        real_path = root / "frontend" / "domain_boundary" / "services" / f"real_{snake_base}_service.gd"
        mock_path = root / "frontend" / "domain_boundary" / "mocks" / f"mock_{snake_base}_service.gd"
        for label, target_path in (("Interface", iface_path), ("Real", real_path), ("Mock", mock_path)):
            if not target_path.is_file():
                report.add_violation(
                    f"BOUNDARY-{label.upper()}-FILE-MISSING",
                    str(target_path.relative_to(root).as_posix()),
                    f"端点 {key[0]}:{key[1]} 对应 {label} 边界文件缺失",
                )
            elif method not in _get_methods(target_path):
                report.add_violation(
                    f"BOUNDARY-{label.upper()}-METHOD-MISSING",
                    str(target_path.relative_to(root).as_posix()),
                    f"端点 {key[0]}:{key[1]} 缺失边界方法声明: {method}()",
                )
        service_required_methods.setdefault(svc, set()).add(method)
    return service_required_methods


def _collect_frontend_called_methods(root: Path) -> set[str]:
    """扫描 frontend/{views,systems,app} 中非测试生产代码的边界服务方法调用。"""
    called_methods: set[str] = set()
    scan_dirs = (
        root / "frontend" / "views",
        root / "frontend" / "systems",
        root / "frontend" / "app",
    )
    method_call_re = re.compile(r"\.([a-z][a-z0-9_]+)\s*\(")
    for directory in scan_dirs:
        if not directory.is_dir():
            continue
        for gd_file in sorted(directory.rglob("*.gd")):
            stripped = strip_gd_comments(gd_file.read_text(encoding="utf-8"))
            called_methods.update(method_call_re.findall(stripped))
    return called_methods


def _check_frontend_wiring(
    root: Path,
    catalog_map: dict[tuple[str, str], dict[str, str]],
    report: WiringAuditReport,
) -> None:
    """校验 Check 4：REQUIRED 端点在非测试前端存在消费调用，DEFERRED 端点显式建账。"""
    called_methods = _collect_frontend_called_methods(root)
    for key in sorted(catalog_map):
        entry = catalog_map[key]
        policy = entry["ui_wiring_policy"]
        method = entry["boundary_method"]
        if policy == "REQUIRED":
            report.required_count += 1
            if not method or method not in called_methods:
                report.add_violation(
                    "WIRING-REQUIRED-UNWIRED",
                    f"{key[0]}:{key[1]}",
                    f"REQUIRED 端点方法 {entry['boundary_service']}.{method}() 在 frontend/views|systems|app 中未找到任何生产调用",
                )
        elif policy == "DEFERRED":
            report.deferred_endpoints.append(
                {
                    "endpoint": f"{key[0]}:{key[1]}",
                    "boundary": f"{entry['boundary_service']}.{method}",
                    "deferred_phase": entry["deferred_phase"],
                }
            )
        elif policy == "AGENT_OR_TEST_ONLY":
            report.agent_or_test_count += 1


def run_protocol_wiring_audit(root: Path) -> WiringAuditReport:
    """执行四向防遗漏协议接线审计并返回聚合报告对象。"""
    report = WiringAuditReport()
    symbols = collect_protocol_symbols(root)
    catalog_list = parse_catalog_endpoints(root, symbols)
    report.catalog_count = len(catalog_list)
    if not catalog_list:
        report.add_violation(
            "CATALOG-EMPTY",
            "backend/contracts/endpoints/backend_protocol_catalog.gd",
            "未能解析出任何协议端点描述符",
        )
        return report

    contracts_data = load_json_dict(root / "config" / "infrastructure" / "contracts.json")
    catalog_map = _check_catalog_and_handlers(root, symbols, catalog_list, contracts_data, report)
    _check_config_whitelists(root, catalog_map, report)
    _check_boundary_contracts(root, catalog_map, report)
    _check_frontend_wiring(root, catalog_map, report)
    return report
