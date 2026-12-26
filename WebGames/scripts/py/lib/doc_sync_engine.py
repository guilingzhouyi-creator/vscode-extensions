#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 文档度量同步引擎)
# 文件路径: WebGames/scripts/py/lib/doc_sync_engine.py
# 架构定位: 声明式文档数值区块解析与防漂移同步核心 (Doc Sync Engine Core)
# 依赖与触发: 触发方: sync_docs.py / audit_doc_sync.py | 上游: doc_sync_rules.json, doc_sync_metrics.py | 下游: 同步报告/磁盘写回 | 运行时: Python 3.10+
# 职责说明: 读取 doc_sync_rules.json 并扫描 Markdown 目标，校验或原位更新 WG-SYNC 区块及运行隔离自检。
# 退出语义与设计依据: 纯引擎模块，由调用方依据结果退出 | 设计依据: 配置驱动单源真相与增量文档零漂移契约
# ------------------------------------------------------------------------------
# 用法示例:
#   from lib.doc_sync_engine import load_sync_rules, run_doc_sync
# ==============================================================================
"""WebGames 固定位置文档数值自动化计算与防漂移核心引擎。"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path
from typing import Any
import json
import re

from lib.doc_sync_metrics import resolve_all_declared_metrics, resolve_metric_value

DEFAULT_RULES_RELPATH: str = "scripts/config/doc_sync_rules.json"
MARKER_PREFIX_DEFAULT: str = "WG-SYNC"


@dataclass(slots=True)
class DriftItem:
    """单处文档同步异常或漂移记录。"""

    file: str
    line: int
    metric_id: str
    kind: str
    expected: str
    actual: str


@dataclass(slots=True)
class DocSyncSummary:
    """全量文档扫描与同步汇总结果。"""

    scanned_files: int = 0
    matched_regions: int = 0
    updated_files: list[str] = field(default_factory=list)
    metrics: dict[str, int] = field(default_factory=dict)
    drifts: list[DriftItem] = field(default_factory=list)
    errors: list[str] = field(default_factory=list)

    @property
    def ok(self) -> bool:
        """是否存在任何错误或未同步漂移。"""
        return not self.errors and not self.drifts


def load_sync_rules(webgames_root: Path) -> dict[str, Any]:
    """读取 doc_sync_rules.json 规则配置。"""
    rules_path = webgames_root / DEFAULT_RULES_RELPATH
    return json.loads(rules_path.read_text(encoding="utf-8"))


def collect_target_files(webgames_root: Path, rules: dict[str, Any]) -> list[Path]:
    """收集 scan_targets 匹配的去重有序 Markdown 文件列表。"""
    seen: set[Path] = set()
    ordered: list[Path] = []
    patterns: list[Any] = rules.get("scan_targets", []) if isinstance(rules.get("scan_targets"), list) else []
    for raw_pattern in patterns:
        for path_item in sorted(webgames_root.glob(str(raw_pattern))):
            resolved = path_item.resolve()
            if path_item.is_file() and resolved not in seen:
                seen.add(resolved)
                ordered.append(path_item)
    return ordered


def _build_marker_pattern(prefix: str) -> re.Pattern[str]:
    """构造单遍扫描 BEGIN/END 标记的正则表达式。"""
    esc = re.escape(prefix)
    return re.compile(rf"<!--\s*{esc}:(BEGIN|END)\s+([a-z0-9_:-]+)\s*-->")


def _line_of_offset(text: str, offset: int) -> int:
    """将字符偏移量转换为 1-based 行号。"""
    return text.count("\n", 0, offset) + 1


def _strip_fenced_code_spans(text: str) -> list[tuple[int, int]]:
    """收集围栏代码块字符区间，避免示例代码块被误判为真实同步区块。"""
    spans: list[tuple[int, int]] = []
    fence_re = re.compile(r"^```[^\n]*\n[\s\S]*?\n```(?=\n|$)", re.M)
    for m in fence_re.finditer(text):
        spans.append((m.start(), m.end()))
    return spans


def _in_spans(pos: int, spans: list[tuple[int, int]]) -> bool:
    """判定偏移是否落在任一代码围栏区间内。"""
    return any(start <= pos < end for start, end in spans)


def _detect_eol(raw_bytes: bytes) -> str:
    """保留目标文件原有换行符约定。"""
    return "\r\n" if b"\r\n" in raw_bytes else "\n"


def _evaluate_paired_region(
    begin_match: re.Match[str],
    end_match: re.Match[str],
    text: str,
    rel_path: str,
    webgames_root: Path,
    rules: dict[str, Any],
    cache: dict[str, int],
    apply: bool,
    drifts: list[DriftItem],
    replacements: list[tuple[int, int, str]],
) -> None:
    """校验并按需替换单个已配对 WG-SYNC 区块正文。"""
    begin_id = begin_match.group(2)
    end_id = end_match.group(2)
    line_no = _line_of_offset(text, begin_match.start())
    if begin_id != end_id:
        drifts.append(DriftItem(rel_path, line_no, begin_id, "MISMATCHED_END", begin_id, end_id))
        return

    resolved = resolve_metric_value(webgames_root, rules, begin_id, cache)
    if resolved is None or resolved < 0:
        drifts.append(DriftItem(rel_path, line_no, begin_id, "UNDECLARED_OR_UNRESOLVABLE", "<valid>", begin_id))
        return

    expected_body = str(resolved)
    body_start = begin_match.end()
    body_end = end_match.start()
    actual_body = text[body_start:body_end]
    if actual_body != expected_body:
        if apply:
            replacements.append((body_start, body_end, expected_body))
        else:
            drifts.append(DriftItem(rel_path, line_no, begin_id, "VALUE_DRIFT", expected_body, actual_body))


def process_markdown_text(
    text: str,
    rel_path: str,
    webgames_root: Path,
    rules: dict[str, Any],
    cache: dict[str, int],
    apply: bool,
) -> tuple[str, int, list[DriftItem]]:
    """单遍词法扫描 Markdown 文本内的同步区块并返回更新文本与漂移清单。"""
    prefix = str(rules.get("marker_prefix", MARKER_PREFIX_DEFAULT))
    marker_re = _build_marker_pattern(prefix)
    code_spans = _strip_fenced_code_spans(text)

    drifts: list[DriftItem] = []
    matched = 0
    replacements: list[tuple[int, int, str]] = []
    open_begin: re.Match[str] | None = None

    for match in marker_re.finditer(text):
        if _in_spans(match.start(), code_spans):
            continue
        kind = match.group(1)
        metric_id = match.group(2)
        if kind == "BEGIN":
            if open_begin is not None:
                drifts.append(DriftItem(rel_path, _line_of_offset(text, open_begin.start()), open_begin.group(2), "UNCLOSED_BEGIN", "<closed>", "<unclosed>"))
            open_begin = match
            continue

        if open_begin is None:
            drifts.append(DriftItem(rel_path, _line_of_offset(text, match.start()), metric_id, "ORPHAN_END", "<paired>", "<orphan>"))
            continue

        matched += 1
        _evaluate_paired_region(open_begin, match, text, rel_path, webgames_root, rules, cache, apply, drifts, replacements)
        open_begin = None

    if open_begin is not None:
        drifts.append(DriftItem(rel_path, _line_of_offset(text, open_begin.start()), open_begin.group(2), "UNCLOSED_BEGIN", "<closed>", "<unclosed>"))

    if not replacements:
        return text, matched, drifts

    chunks: list[str] = []
    cursor = 0
    for start_idx, end_idx, new_body in replacements:
        chunks.append(text[cursor:start_idx])
        chunks.append(new_body)
        cursor = end_idx
    chunks.append(text[cursor:])
    return "".join(chunks), matched, drifts


def run_doc_sync(webgames_root: Path, apply: bool = False) -> DocSyncSummary:
    """执行全库文档数值同步或零漂移校验。"""
    rules = load_sync_rules(webgames_root)
    cache, errors = resolve_all_declared_metrics(webgames_root, rules)
    summary = DocSyncSummary(metrics=dict(cache), errors=errors)

    for target_file in collect_target_files(webgames_root, rules):
        summary.scanned_files += 1
        raw_bytes = target_file.read_bytes()
        eol = _detect_eol(raw_bytes)
        normalized = raw_bytes.decode("utf-8").replace("\r\n", "\n")
        rel_path = target_file.relative_to(webgames_root).as_posix()

        updated_text, count, file_drifts = process_markdown_text(
            normalized, rel_path, webgames_root, rules, cache, apply=apply
        )
        summary.matched_regions += count
        summary.drifts.extend(file_drifts)
        summary.metrics = dict(cache)

        if apply and updated_text != normalized:
            out_bytes = updated_text.replace("\n", eol).encode("utf-8")
            target_file.write_bytes(out_bytes)
            summary.updated_files.append(rel_path)

    return summary


def run_self_test(webgames_root: Path) -> list[str]:
    """使用合成文档验证漂移检测、未闭合标记与动态域计数，返回失败断言列表。"""
    rules = load_sync_rules(webgames_root)
    cache, errors = resolve_all_declared_metrics(webgames_root, rules)
    failures: list[str] = list(errors)

    expected_ws = resolve_metric_value(webgames_root, rules, "domain_gd:world_state", cache)
    if expected_ws is None or expected_ws <= 0:
        failures.append("无法解析动态域指标 domain_gd:world_state")
        return failures
    if cache.get("wg_domains_exempt", 0) <= 0 or cache.get("wg_domains_exempt_gd", 0) <= 0:
        failures.append(f"豁免基础设施域计数异常: {cache.get('wg_domains_exempt')}/{cache.get('wg_domains_exempt_gd')}")
        return failures

    drift_doc = "源码数 <!-- WG-SYNC:BEGIN wg_infra_gd -->0<!-- WG-SYNC:END wg_infra_gd -->\n"
    _, _, drifts = process_markdown_text(drift_doc, "synthetic.md", webgames_root, rules, dict(cache), apply=False)
    if not any(d.kind == "VALUE_DRIFT" for d in drifts):
        failures.append("漂移样本未触发 VALUE_DRIFT")

    updated, _, apply_drifts = process_markdown_text(drift_doc, "synthetic.md", webgames_root, rules, dict(cache), apply=True)
    if apply_drifts or f">{cache['wg_infra_gd']}<" not in updated:
        failures.append("自动写回样本未正确更新为真实计数")

    broken_doc = (
        "<!-- WG-SYNC:BEGIN ghost_metric -->1<!-- WG-SYNC:END ghost_metric -->\n"
        "<!-- WG-SYNC:BEGIN wg_infra_gd -->1\n"
        "<!-- WG-SYNC:BEGIN wg_infra_gd -->1<!-- WG-SYNC:END wg_frontend_gd -->\n"
    )
    _, _, bad_drifts = process_markdown_text(broken_doc, "broken.md", webgames_root, rules, dict(cache), apply=False)
    kinds = {d.kind for d in bad_drifts}
    if not {"UNDECLARED_OR_UNRESOLVABLE", "UNCLOSED_BEGIN", "MISMATCHED_END"}.issubset(kinds):
        failures.append(f"结构校验遗漏异常类别: {sorted(kinds)}")

    dyn_doc = f"<!-- WG-SYNC:BEGIN domain_gd:world_state -->{expected_ws}<!-- WG-SYNC:END domain_gd:world_state -->"
    _, _, dyn_drifts = process_markdown_text(dyn_doc, "dyn.md", webgames_root, rules, dict(cache), apply=False)
    if dyn_drifts:
        failures.append(f"动态域指标匹配出现意外漂移: {dyn_drifts}")

    return failures
