#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 协议接线解析基元)
# 文件路径: WebGames/scripts/py/lib/protocol_wiring_parser.py
# 架构定位: GDScript 协议常量、Catalog 端点与后端处理器动作静态解析器
# 依赖与触发: 触发方: audit_protocol_wiring.py | 上游: backend/contracts/ 与 handler | 下游: protocol_wiring_checks | 运行时: Python 3.10+
# 职责说明: 剥离注释、解析协议常量符号表、_add_entry 注册目录、dispatch/match 动作与通配处理器域
# 退出语义与设计依据: 工具库模块，无进程退出码 | 设计依据: 跨端协议单源与防遗漏接线静态分析规范
# ------------------------------------------------------------------------------
# 用法示例:
#   from lib.protocol_wiring_parser import collect_protocol_symbols, parse_catalog_endpoints
# ==============================================================================
"""协议四向接线静态解析基元：符号表、Catalog 目录与处理器分支提取。"""

from __future__ import annotations
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any
import json
import re

VALID_AUTH_POLICIES: frozenset[str] = frozenset({"REQUIRED", "ANONYMOUS_ALLOWED"})
VALID_ACTOR_POLICIES: frozenset[str] = frozenset({"HUMAN_ONLY", "HUMAN_AND_AGENT"})
VALID_UI_WIRING_POLICIES: frozenset[str] = frozenset(
    {"REQUIRED", "DEFERRED", "AGENT_OR_TEST_ONLY"}
)
HANDLER_FILES: tuple[str, ...] = (
    "backend/domains/account/services/account_protocol_handler.gd",
    "backend/domains/world_gateway/world_gateway_protocol_handler.gd",
    "backend/domains/character_creation/character_creation_protocol_handler.gd",
    "backend/domains/lifecycle/services/lifecycle_protocol_handler.gd",
    "backend/domains/game_settings/game_settings_protocol_handler.gd",
    "backend/domains/world_state/services/esc_menu_backend_service.gd",
    "backend/domains/world_state/services/unified_protocol_dispatcher.gd",
    "backend/domains/world_state/services/gameplay_domain_protocol_handler.gd",
    "backend/domains/world_state/services/gameplay_social_protocol_handler.gd",
)

_CONST_STR_RE = re.compile(
    r'^(?:const|static\s+const)\s+([A-Z0-9_]+)\s*(?::\s*String)?\s*:?=\s*"([^"]+)"'
)
_LOCAL_CONST_RE = re.compile(
    r'^\s*const\s+([A-Z0-9_]+)\s*:?=\s*("[^"]+"|[A-Za-z0-9_.]+)'
)
_ADD_ENTRY_RE = re.compile(r"(?<!func\s)_add_entry\s*\((.*?)\)", re.DOTALL)
_CLASS_NAME_RE = re.compile(r"^\s*class_name\s+([A-Za-z0-9_]+)\b", re.MULTILINE)
_ACTION_EQ_RE = re.compile(
    r'(?:request\.)?action_type\s*==\s*("([A-Z][A-Z0-9_]+)"|([A-Za-z0-9_]+\.[A-Z0-9_]+))'
)


@dataclass
class WiringAuditReport:
    """四向防遗漏接线静态审计聚合结果结构。"""

    violations: list[dict[str, str]] = field(default_factory=list)
    catalog_count: int = 0
    contracts_json_count: int = 0
    required_count: int = 0
    deferred_endpoints: list[dict[str, str]] = field(default_factory=list)
    agent_or_test_count: int = 0

    def add_violation(self, rule_id: str, target: str, message: str) -> None:
        """追加一条结构化违规项。"""
        self.violations.append(
            {"rule": rule_id, "target": target, "message": message}
        )


def strip_gd_comments(text: str) -> str:
    """剥离 GDScript 单行注释，保留字符串字面量与有效逻辑。"""
    cleaned_lines: list[str] = []
    for raw_line in text.splitlines():
        in_single = False
        in_double = False
        escaped = False
        cut_index = len(raw_line)
        for index, char in enumerate(raw_line):
            if escaped:
                escaped = False
                continue
            if char == "\\":
                escaped = True
                continue
            if char == "'" and not in_double:
                in_single = not in_single
            elif char == '"' and not in_single:
                in_double = not in_double
            elif char == "#" and not in_single and not in_double:
                cut_index = index
                break
        cleaned_lines.append(raw_line[:cut_index])
    return "\n".join(cleaned_lines)


def camel_to_snake(name: str) -> str:
    """将 PascalCase 接口名转换为 snake_case 文件名后缀。"""
    if name.startswith("I") and len(name) > 1 and name[1].isupper():
        name = name[1:]
    if name.endswith("Service"):
        name = name[: -len("Service")]
    step_one = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", name)
    return step_one.lower()


def collect_protocol_symbols(root: Path) -> dict[str, str]:
    """扫描 backend/contracts/{protocols,endpoints}/*.gd 提取类常量符号表。"""
    symbols: dict[str, str] = {}
    search_dirs = (
        root / "backend" / "contracts" / "protocols",
        root / "backend" / "contracts" / "endpoints",
    )
    for directory in search_dirs:
        if not directory.is_dir():
            continue
        for gd_file in sorted(directory.glob("*.gd")):
            raw_text = gd_file.read_text(encoding="utf-8")
            stripped = strip_gd_comments(raw_text)
            class_match = _CLASS_NAME_RE.search(stripped)
            if not class_match:
                continue
            class_symbol = class_match.group(1)
            for line in stripped.splitlines():
                const_match = _CONST_STR_RE.match(line.strip())
                if const_match:
                    symbols[f"{class_symbol}.{const_match.group(1)}"] = (
                        const_match.group(2)
                    )
    return symbols


def _resolve_token(token: str, local_aliases: dict[str, str], symbols: dict[str, str]) -> str:
    """将 GDScript 局部别名或类名常量解析为字符串字面量。"""
    clean = token.strip()
    if len(clean) >= 2 and clean[0] == '"' and clean[-1] == '"':
        return clean[1:-1]
    if clean in local_aliases:
        return local_aliases[clean]
    if clean in symbols:
        return symbols[clean]
    return clean


def parse_catalog_endpoints(
    root: Path, symbols: dict[str, str]
) -> list[dict[str, str]]:
    """静态解析 backend_protocol_catalog.gd 中的全部 _add_entry 端点注册项。"""
    catalog_path = (
        root / "backend" / "contracts" / "endpoints" / "backend_protocol_catalog.gd"
    )
    if not catalog_path.is_file():
        return []
    stripped = strip_gd_comments(catalog_path.read_text(encoding="utf-8"))
    local_aliases: dict[str, str] = {}
    for line in stripped.splitlines():
        local_match = _LOCAL_CONST_RE.match(line)
        if local_match:
            alias_name = local_match.group(1)
            alias_val = _resolve_token(local_match.group(2), local_aliases, symbols)
            local_aliases[alias_name] = alias_val

    endpoints: list[dict[str, str]] = []
    for entry_match in _ADD_ENTRY_RE.finditer(stripped):
        raw_args = [part.strip() for part in entry_match.group(1).split(",") if part.strip()]
        if len(raw_args) < 9:
            continue
        resolved = [_resolve_token(arg, local_aliases, symbols) for arg in raw_args[1:]]
        deferred_phase = resolved[8] if len(resolved) >= 9 else ""
        endpoints.append(
            {
                "domain": resolved[0],
                "action_type": resolved[1],
                "link_id": resolved[2],
                "auth_policy": resolved[3],
                "actor_policy": resolved[4],
                "boundary_service": resolved[5],
                "boundary_method": resolved[6],
                "ui_wiring_policy": resolved[7],
                "deferred_phase": deferred_phase,
            }
        )
    return endpoints


def extract_handler_actions(root: Path, symbols: dict[str, str]) -> dict[str, set[str]]:
    """提取所有后端协议处理器文件中的已实现动作集合。"""
    actions_by_file: dict[str, set[str]] = {}
    for rel_path in HANDLER_FILES:
        file_path = root / rel_path
        if not file_path.is_file():
            continue
        stripped = strip_gd_comments(file_path.read_text(encoding="utf-8"))
        found_actions: set[str] = set()

        for eq_match in _ACTION_EQ_RE.finditer(stripped):
            if eq_match.group(2):
                found_actions.add(eq_match.group(2))
            elif eq_match.group(3):
                resolved = symbols.get(eq_match.group(3), "")
                if resolved:
                    found_actions.add(resolved)

        lines = stripped.splitlines()
        in_action_match = False
        match_indent = 0
        case_indent: int | None = None
        for line in lines:
            stripped_line = line.strip()
            if not stripped_line:
                continue
            indent = len(line) - len(line.lstrip("\t "))
            if re.match(r"match\s+(?:request\.)?action_type\s*:", stripped_line):
                in_action_match = True
                match_indent = indent
                case_indent = None
                continue
            if in_action_match:
                if indent <= match_indent and not stripped_line.startswith("_"):
                    in_action_match = False
                    case_indent = None
                    continue
                if case_indent is None and indent > match_indent:
                    case_indent = indent
                if (
                    case_indent is not None
                    and indent == case_indent
                    and stripped_line.endswith(":")
                    and not stripped_line.startswith("_")
                ):
                    case_expr = stripped_line[:-1]
                    for case_part in case_expr.split(","):
                        resolved = _resolve_token(case_part.strip(), {}, symbols)
                        if re.match(r"^[A-Z][A-Z0-9_]+$", resolved):
                            found_actions.add(resolved)
        actions_by_file[rel_path] = found_actions
    return actions_by_file


def collect_wildcard_handler_domains(root: Path) -> set[str]:
    """检测对整域统一响应或含无条件成功回退、未严格拒绝未知动作的处理器域集合。"""
    wildcard_domains: set[str] = set()
    domain_handler_funcs = (
        ("backend/domains/world_state/services/gameplay_domain_protocol_handler.gd", "monster_ecology", "_handle_ecology"),
        ("backend/domains/world_state/services/gameplay_domain_protocol_handler.gd", "world_navigation", "_handle_navigation"),
        ("backend/domains/world_state/services/gameplay_social_protocol_handler.gd", "mail", "_handle_mail"),
        ("backend/domains/world_state/services/gameplay_social_protocol_handler.gd", "guild", "_handle_guild"),
        ("backend/domains/world_state/services/gameplay_social_protocol_handler.gd", "misc_edge", "_handle_misc_edge"),
        ("backend/domains/world_state/services/gameplay_social_protocol_handler.gd", "system_save", "_handle_system_save"),
        ("backend/domains/world_state/services/gameplay_social_protocol_handler.gd", "gm_command", "_handle_gm_command"),
    )
    for rel_path, domain_name, func_name in domain_handler_funcs:
        file_path = root / rel_path
        if not file_path.is_file():
            continue
        text = strip_gd_comments(file_path.read_text(encoding="utf-8"))
        func_match = re.search(rf"func\s+{func_name}\s*\((.*?)(?=\nstatic\s+func|\nfunc|\Z)", text, re.DOTALL)
        if func_match and "UnifiedProtocolFactory.create_unhandled_action_response" not in func_match.group(1):
            wildcard_domains.add(domain_name)
    return wildcard_domains


def load_json_dict(path: Path) -> dict[str, Any]:
    """安全读取 JSON 文件为字典，失败时返回空字典。"""
    if not path.is_file():
        return {}
    try:
        parsed = json.loads(path.read_text(encoding="utf-8"))
        return parsed if isinstance(parsed, dict) else {}
    except (OSError, ValueError):
        return {}
