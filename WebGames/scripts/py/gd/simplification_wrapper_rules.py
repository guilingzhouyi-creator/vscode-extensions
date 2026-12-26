#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · GDScript 透传跳板规则)
# 文件路径: WebGames/scripts/py/gd/simplification_wrapper_rules.py
# 架构定位: GDScript 单句透传、var-bounce 与空容器跳板静态检测子模块 (SIM-WRP-002)
# 依赖与触发: 触发方: gd/simplification_rules.py | 上游: backend/ 与 frontend/ *.gd | 下游: SimplificationFinding 列表 | 运行时: Python 3.10+
# 职责说明: 解析跨行函数签名与函数体语句，拦截单句直传、var-bounce 二行跳板及空容器私有工厂封装
# 退出语义与设计依据: 规则子模块，无进程退出码 | 设计依据: SIM-WRP-002 反无效嵌套跳板与门面豁免协议
# ------------------------------------------------------------------------------
# 用法示例:
#   from gd.simplification_wrapper_rules import check_passthrough_trampolines
# ==============================================================================
"""GDScript 单语句透传与 var-bounce 无效跳板函数静态审查实现。"""

from __future__ import annotations
from pathlib import Path
from typing import Any, Callable
import re

from gd.gd_common import strip_gd_comment

_PASSTHROUGH_FUNC_RE = re.compile(r"^([ \t]*)(?:static\s+)?func\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(")
_PASSTHROUGH_CALL_RE = re.compile(
    r"^(?:return\s+)?([A-Za-z_][A-Za-z0-9_.]*(?:\([^()]*\))?\.[A-Za-z_][A-Za-z0-9_]*|[A-Za-z_][A-Za-z0-9_.]*)\s*\((.*)\)\s*$"
)
_VAR_BOUNCE_ASSIGN_RE = re.compile(r"^var\s+([A-Za-z_][A-Za-z0-9_]*)(?:\s*:\s*[A-Za-z0-9_.\[\]]+)?\s*:?=\s*(.+)$")
_VAR_BOUNCE_RETURN_RE = re.compile(r"^return\s+([A-Za-z_][A-Za-z0-9_]*)\s*$")
_EMPTY_CONTAINER_RETURN_RE = re.compile(r"^return\s+(?:\[\]|\{\})\s*$")
_TRAILING_AS_RE = re.compile(r"\s+as\s+[A-Za-z_][A-Za-z0-9_.]*\s*$")
_PASSTHROUGH_SLOT_RE = re.compile(r"^on_[A-Za-z0-9_]+_(pressed|selected|changed|submitted|toggled)$")
_PASSTHROUGH_EXEMPT_NAMES = frozenset({
    "_init", "_ready", "_exit_tree", "_process", "_physics_process",
    "_input", "_unhandled_input", "reset_for_tests", "serialize",
})
_PASSTHROUGH_EXEMPT_CALLEE_PREFIXES = (
    "super", "GameConfig.", "UIIntermediary.", "LocalizationManager.",
    "ErrorReporter.", "EventBusCore.", "ServiceLocator.", "_msg",
)
_PASSTHROUGH_EXEMPT_CALLEE_SUFFIXES = (
    ".new", ".emit", ".connect", ".duplicate", ".erase", ".clear",
    ".is_valid", ".grab_focus", ".sha256_text", ".size", ".is_empty", ".keys", ".values", ".has",
)
_PASSTHROUGH_EXEMPT_CALLEES = frozenset({
    "maxi", "mini", "clamp", "apply_snapshot",
    "get_string", "get_bool", "get_int", "get_float", "get_array", "get_dict",
})
_OPEN_BRACKETS = ("(", "[", "{")
_CLOSE_BRACKETS = (")", "]", "}")


def _strip_trailing_as(expr: str) -> str:
    """剥离末尾类型强转 `as Type` 以便识别带强转的透传调用。"""
    return _TRAILING_AS_RE.sub("", expr).strip()


def _collect_header_context(lines: list[str], func_idx: int, sig_end: int) -> str:
    """向上跨任意多行注释/`##`/`@`注解与空行回溯收集函数头部注解上下文。"""
    ctx_start = func_idx
    scan_idx = func_idx - 1
    while scan_idx >= 0:
        stripped = lines[scan_idx].strip()
        if not stripped or stripped.startswith("#") or stripped.startswith("@"):
            ctx_start = scan_idx
            scan_idx -= 1
            continue
        break
    return "\n".join(lines[ctx_start : sig_end + 1])


def _split_top_level_csv(raw_text: str) -> list[str]:
    """按顶层逗号切分参数列表（忽略括号与引号内逗号）。"""
    parts: list[str] = []
    current: list[str] = []
    depth = 0
    quote_char = ""
    escaped = False
    for ch in raw_text:
        if escaped:
            current.append(ch)
            escaped = False
            continue
        if quote_char:
            current.append(ch)
            if ch == "\\":
                escaped = True
            elif ch == quote_char:
                quote_char = ""
            continue
        if ch in ("'", '"'):
            quote_char = ch
            current.append(ch)
        elif ch in ("(", "[", "{"):
            depth += 1
            current.append(ch)
        elif ch in (")", "]", "}"):
            depth = max(0, depth - 1)
            current.append(ch)
        elif ch == "," and depth == 0:
            token = "".join(current).strip()
            if token:
                parts.append(token)
            current = []
        else:
            current.append(ch)
    tail = "".join(current).strip()
    if tail:
        parts.append(tail)
    return parts


def _collect_func_signature(lines: list[str], start_idx: int, open_paren_col: int) -> tuple[int, list[str], str] | None:
    """收集可能跨行的 func 签名，返回 (签名结束行索引, 参数名列表, 同行内联语句)。"""
    depth, raw_params, capturing = 0, [], False
    for j in range(start_idx, min(len(lines), start_idx + 20)):
        code = strip_gd_comment(lines[j])
        for k in range(open_paren_col if j == start_idx else 0, len(code)):
            ch = code[k]
            if ch == "(":
                if not capturing and depth == 0:
                    capturing, depth = True, 1
                    continue
                depth += 1
            elif ch == ")":
                depth -= 1
                if capturing and depth == 0:
                    has_colon = ":" in code[k + 1 :].strip() or any(":" in strip_gd_comment(lines[m]) for m in range(j + 1, min(len(lines), j + 3)))
                    if not has_colon:
                        return None
                    sig_end = next((m for m in range(j, len(lines)) if ":" in strip_gd_comment(lines[m])), -1)
                    if sig_end < 0:
                        return None
                    sig_line = strip_gd_comment(lines[sig_end])
                    sig_tail = sig_line[k + 1 :] if sig_end == j else sig_line
                    colon_pos = sig_tail.find(":")
                    inline_stmt = sig_tail[colon_pos + 1 :].strip() if colon_pos >= 0 else ""
                    param_names = [item.split(":")[0].split("=")[0].strip() for item in _split_top_level_csv("".join(raw_params))]
                    return sig_end, [p for p in param_names if p], inline_stmt
            if capturing and depth > 0:
                raw_params.append(ch)
        if capturing and depth > 0:
            raw_params.append(" ")
    return None


def _collect_body_stmts(lines: list[str], body_start: int, func_indent: int, inline_stmt: str = "", max_stmts: int = 2) -> list[str] | None:
    """收集函数体可执行语句列表（支持同行内联体）；超过 max_stmts 或为空返回 None。"""
    stmts: list[str] = [inline_stmt] if inline_stmt else []
    buf: list[str] = []
    depth = 0
    for idx in range(body_start, len(lines)):
        raw = lines[idx]
        stripped = strip_gd_comment(raw).strip()
        if not stripped:
            continue
        if depth == 0 and (len(raw) - len(raw.lstrip())) <= func_indent:
            break
        buf.append(stripped)
        for ch in stripped:
            depth = depth + 1 if ch in _OPEN_BRACKETS else (max(0, depth - 1) if ch in _CLOSE_BRACKETS else depth)
        if depth == 0:
            stmts.append(" ".join(buf))
            buf = []
            if len(stmts) > max_stmts:
                return None
    if buf:
        stmts.append(" ".join(buf))
    return stmts if stmts and len(stmts) <= max_stmts else None


def _is_forwarding_call(expr: str, func_name: str, param_names: list[str]) -> str | None:
    """若表达式构成直接 1:1 透传调用（含实例/链式成员/静态/本地调用）则返回目标名，否则返回 None。"""
    m_call = _PASSTHROUGH_CALL_RE.match(_strip_trailing_as(expr))
    if not m_call:
        return None
    callee = m_call.group(1)
    if (
        callee.startswith(_PASSTHROUGH_EXEMPT_CALLEE_PREFIXES)
        or callee.endswith(_PASSTHROUGH_EXEMPT_CALLEE_SUFFIXES)
        or callee in _PASSTHROUGH_EXEMPT_CALLEES
    ):
        return None
    call_args = _split_top_level_csv(m_call.group(2))
    if call_args != param_names:
        return None
    target_short = callee[5:] if callee.startswith("self.") else callee
    if ("." not in callee or callee.startswith("self.")) and target_short == func_name:
        return None
    return callee


def _detect_passthrough_reason(
    stmts: list[str], func_name: str, param_names: list[str]
) -> str | None:
    """检测单句直传、空容器私有工厂或 var-bounce 二行跳板并生成精确提示语。"""
    if len(stmts) == 1:
        stmt_norm = _strip_trailing_as(stmts[0])
        if func_name.startswith("_") and not param_names and _EMPTY_CONTAINER_RETURN_RE.match(stmt_norm):
            return f"私有函数「{func_name}」仅构造并返回空容器，属于无效跳板封装"
        callee = _is_forwarding_call(stmts[0], func_name, param_names)
        if callee:
            return f"函数「{func_name}」仅含单语句直接 1:1 透传调用「{callee}」，形成无效嵌套跳板"
        return None

    if len(stmts) == 2:
        m_assign = _VAR_BOUNCE_ASSIGN_RE.match(stmts[0])
        m_ret = _VAR_BOUNCE_RETURN_RE.match(_strip_trailing_as(stmts[1]))
        if m_assign and m_ret and m_assign.group(1) == m_ret.group(1):
            callee = _is_forwarding_call(m_assign.group(2), func_name, param_names)
            if callee:
                return f"函数「{func_name}」通过临时变量中转直接 1:1 透传调用「{callee}」，形成无效跳板"
    return None


def check_passthrough_trampolines(
    lines: list[str], rel: Path, rel_posix: str, is_exempt: Callable[[str, str], bool],
    rule_cfg: dict[str, Any], finding_cls: type[Any], findings: list[Any],
) -> None:
    """SIM-WRP-002: 阻断单语句/同行内联/var-bounce 1:1 透传转发、实例委托及空容器私有跳板。"""
    if is_exempt("SIM-WRP-002", rel_posix) or any(seg in rel_posix for seg in ("/interfaces/", "/mocks/", "frontend/domain_boundary/")):
        return
    default_fix = "直接调用目标方法或内联消除冗余包装；若属架构边界门面请在上方标注 # facade: <理由>"
    idx = 0
    while idx < len(lines):
        m_fn = _PASSTHROUGH_FUNC_RE.match(strip_gd_comment(lines[idx]))
        if not m_fn:
            idx += 1
            continue
        func_indent, func_name, open_col = len(m_fn.group(1)), m_fn.group(2), m_fn.end() - 1
        parsed = _collect_func_signature(lines, idx, open_col)
        if not parsed:
            idx += 1
            continue
        sig_end, param_names, inline_stmt = parsed
        header_ctx = _collect_header_context(lines, idx, sig_end)
        if (
            func_name in _PASSTHROUGH_EXEMPT_NAMES
            or func_name.startswith(("_on_", "on_screen_"))
            or (rel_posix.endswith("base_screen.gd") and (func_name == "back" or (func_name.startswith("show_") and func_name.endswith("_state"))))
            or _PASSTHROUGH_SLOT_RE.match(func_name)
            or any(tok in header_ctx for tok in ("# facade:", "@override", "interface implementation", "vtable proxy"))
        ):
            idx = sig_end + 1
            continue
        stmts = _collect_body_stmts(lines, sig_end + 1, func_indent, inline_stmt)
        reason = _detect_passthrough_reason(stmts, func_name, param_names) if stmts else None
        if reason:
            findings.append(finding_cls(
                rule_id="SIM-WRP-002", level=rule_cfg.get("level", "ERROR"), file_path=rel,
                line_number=idx + 1, message=reason, fix_suggestion=rule_cfg.get("fix_suggestion", default_fix),
            ))
        idx = sig_end + 1
