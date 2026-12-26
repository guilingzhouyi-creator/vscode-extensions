#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 静态审计体系)
# 文件路径: WebGames/scripts/py/audit_arch_static.py
# 架构定位: 原生静态分析架构护栏 (Native Static Architecture Guard)
# 依赖与触发: 触发方: audit_runner / 本地 CLI | 上游: config/ 与 backend/ | 下游: 门禁报告 | 运行时: Python 3.10+
# 职责说明: 纯原生静态审计领域架构合规性，断言领域目录、配置表落地、测试注册、确定性随机、文档计数、配置键存在性、退役契约、边界隔离、错误码登记一致性、持久化契约对称性与全库日志收敛白名单
# 退出语义与设计依据: 退出码: 0=合规, 1=阻断违规 | 设计依据: test_architecture_guard.gd 原生等价实现与全域代码规范
# ------------------------------------------------------------------------------
# 用法示例:
#   python scripts/py/audit_arch_static.py
#   python scripts/py/audit_arch_static.py --json
# ==============================================================================
"""架构护栏纯原生静态审计引擎：无需冷启动 Godot 引擎，毫秒级断言全域架构契约。"""

from dataclasses import dataclass
from pathlib import Path
from typing import Any
import argparse
import json
import re
import sys
import time

from audit_common import ensure_utf8_stdout, resolve_repo_root
from lib.arch_guard_rules import (
  check_tc_arch_09,
  check_tc_arch_10,
  check_tc_arch_11,
  check_tc_arch_12,
  check_tc_arch_13,
  check_tc_arch_14,
)
ensure_utf8_stdout()

RES_PREFIX = "res://"
ROOT = resolve_repo_root()
DOMAINS_DIR = ROOT / "backend" / "domains"
BACKEND_DIR = ROOT / "backend"
CONFIG_DIR = ROOT / "config"
MANIFEST_FILE = ROOT / "config" / "infrastructure" / "domains.json"
GUARD_FILE = ROOT / "tests" / "guards" / "test_architecture_guard.gd"
REGISTRY_FILE = ROOT / "tests" / "test_registry.gd"
ROUTER_FILE = ROOT / "backend" / "infrastructure" / "config_router_engine.gd"

RNG_IMPL_FILE = "deterministic_rng.gd"
FORBIDDEN_RANDOM_CALLS = ("randf", "randi", "randomize")
IDENT_CHARS = frozenset("._0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ")

DOC_FILES = ("README.md", "config/README.md")
DOMAIN_COUNT_PATTERNS = (
  r"后端\s*(\d+)\s*个业务领域",
  r"#\s*(\d+)\s*个业务领域",
  r"覆盖\s*(\d+)\s*领域",
  r"\|\s*领域数\s*\|\s*(\d+)\s*\|",
  r"领域总数\s*[:：]\s*(\d+)",
)

CONFIG_CALL_RE = re.compile(
  r'GameConfig\.(?:get_string|get_int|get_float|get_bool|get_dict|get_array|get_value|has)\s*\(\s*(?:"([^"]+)"|(GameConfigTables\.[A-Z0-9_]+))\s*,\s*"([^"]*)"'
)
TOKEN_RE = re.compile(r'("(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|#[^\r\n]*)')
RANDOM_CALL_RE = re.compile(r"\b(randf|randi|randomize)\s*\(")
RE_DOMAIN_LITERAL = re.compile(r'"(domains\.[A-Za-z0-9_]+(?:\.[A-Za-z0-9_]+)*)"')
RE_TABLE_CONST = re.compile(r"\bGameConfigTables\.([A-Z0-9_]+)\b")
TABLES_CONTRACT_FILE = ROOT / "backend" / "contracts" / "constants" / "game_config_tables.gd"


def strip_comments(source: str) -> str:
  """剥离单行注释并以等长空格填充，保留字符串字面量内容与行偏移。"""
  def repl(m: re.Match) -> str:
    s = m.group(0)
    if s.startswith("#"):
      return " " * len(s)
    return s
  return TOKEN_RE.sub(repl, source)


def strip_non_code(source: str) -> str:
  """清空注释与字符串内部内容（保留引号边界），用于裸函数调用分析。"""
  def repl(m: re.Match) -> str:
    s = m.group(0)
    if s.startswith("#"):
      return " " * len(s)
    delim = s[0]
    return delim + (" " * (len(s) - 2)) + delim
  return TOKEN_RE.sub(repl, source)


def is_dynamic_key(key: str) -> bool:
  """判定配置键路径是否为静态不可推导的动态表达式。"""
  if not key:
    return True
  if key.endswith("/"):
    return True
  if "+" in key or "%" in key:
    return True
  return False


def make_result(test_name: str, violations: list[str]) -> dict[str, Any]:
  """构造统一测试结果字典。"""
  return {
    "test": test_name,
    "passed": len(violations) == 0,
    "violations": violations,
  }


class ArchitectureAuditContext:
  """架构审计静态提取上下文与单趟缓存容器。"""

  def __init__(self, root: Path) -> None:
    self.root = root
    self.manifest: list[dict[str, Any]] = []
    self.cross_cutting_suites: list[str] = []
    self.primary_aliases: dict[str, str] = {}
    self.domain_subtables: dict[str, list[str]] = {}
    self.backend_files: list[Path] = []
    self.infra_gd_files: list[Path] = []
    self.frontend_gd_files: list[Path] = []
    self.gd_sources: dict[Path, tuple[str, str]] = {}
    self.domain_gd_files: dict[str, list[Path]] = {}
    self.table_key_cache: dict[str, dict[str, bool] | None] = {}
    self.table_const_map: dict[str, str] = {}

  def _load_table_constants(self) -> None:
    if not TABLES_CONTRACT_FILE.exists():
      return
    for line in TABLES_CONTRACT_FILE.read_text(encoding="utf-8").splitlines():
      m = re.match(r'^const\s+([A-Z0-9_]+)\s*:\s*String\s*=\s*"([^"]+)"', line.strip())
      if m:
        self.table_const_map[m.group(1)] = m.group(2)

  def _load_manifest_config(self) -> None:
    if MANIFEST_FILE.exists():
      try:
        data = json.loads(MANIFEST_FILE.read_text(encoding="utf-8"))
        self.manifest = data.get("domains", [])
      except Exception:
        self.manifest = []

  def _load_cross_cutting_suites(self) -> None:
    if GUARD_FILE.exists():
      guard_text = GUARD_FILE.read_text(encoding="utf-8")
      m_cc = re.search(r"CROSS_CUTTING_SUITES:\s*Array\[String\]\s*=\s*\[(.*?)\]\n\n", guard_text, re.DOTALL)
      if m_cc:
        self.cross_cutting_suites = re.findall(r'"(res://[^"]+)"', m_cc.group(1))

  def _load_router_tables(self) -> None:
    if not ROUTER_FILE.exists():
      return
    router_text = ROUTER_FILE.read_text(encoding="utf-8")
    m_aliases = re.search(r"_primary_aliases:\s*Dictionary\s*=\s*\{(.*?)\}", router_text, re.DOTALL)
    if m_aliases:
      for k, v in re.findall(r'"([^"]+)":\s*"([^"]+)"', m_aliases.group(1)):
        self.primary_aliases[k] = v

    m_subtables = re.search(r"_domain_subtables:\s*Dictionary\s*=\s*\{(.*?)\n\}", router_text, re.DOTALL)
    if m_subtables:
      for block in re.finditer(r'"([^"]+)":\s*\[(.*?)\]', m_subtables.group(1), re.DOTALL):
        k = block.group(1)
        items = re.findall(r'"([^"]+)"', block.group(2))
        self.domain_subtables[k] = items

  def _index_backend_files(self) -> None:
    self.backend_files = sorted(BACKEND_DIR.rglob("*.gd"))
    infra_dir = BACKEND_DIR / "infrastructure"
    for file_path in self.backend_files:
      raw = file_path.read_text(encoding="utf-8")
      stripped_c = strip_comments(raw)
      self.gd_sources[file_path] = (raw, stripped_c)
      if DOMAINS_DIR in file_path.parents:
        rel = file_path.relative_to(DOMAINS_DIR)
        domain_id = rel.parts[0]
        if domain_id not in self.domain_gd_files:
          self.domain_gd_files[domain_id] = []
        self.domain_gd_files[domain_id].append(file_path)
      elif infra_dir in file_path.parents:
        self.infra_gd_files.append(file_path)

  def _index_frontend_files(self) -> None:
    frontend_dir = self.root / "frontend"
    if not frontend_dir.exists():
      return
    self.frontend_gd_files = sorted(frontend_dir.rglob("*.gd"))
    for file_path in self.frontend_gd_files:
      raw = file_path.read_text(encoding="utf-8")
      stripped_c = strip_comments(raw)
      self.gd_sources[file_path] = (raw, stripped_c)

  def initialize(self) -> None:
    """一次性加载清单、路由表、测试套件定义与前后端全量脚本缓存。"""
    self._load_manifest_config()
    self._load_cross_cutting_suites()
    self._load_router_tables()
    self._load_table_constants()
    self._index_backend_files()
    self._index_frontend_files()

  def get_subtables_for_domain(self, domain_name: str) -> list[str]:
    """获取指定领域下辖的细分子表清单（与 ConfigRouterEngine 一致）。"""
    if domain_name in self.domain_subtables:
      return list(self.domain_subtables[domain_name])
    if domain_name in self.primary_aliases:
      return [self.primary_aliases[domain_name]]
    parts = domain_name.split(".")
    if len(parts) == 2 and parts[0] == "domains":
      return [f"{parts[0]}.{parts[1]}.core"]
    return []

  def table_path_rel(self, table_name: str) -> str:
    """表名转相对路径（<层>.<名> -> config/<层>/<名>.json）。"""
    parts = table_name.split(".")
    if len(parts) >= 2:
      return "config/" + "/".join(parts) + ".json"
    return f"config/{table_name}.json"

  def table_file_exists(self, table_name: str) -> bool:
    """检查物理配置表文件是否存在。"""
    return (self.root / self.table_path_rel(table_name)).exists()

  def get_table_keys(self, table_name: str) -> dict[str, bool] | None:
    """递归摊平并缓存配置表全部合法键路径。"""
    if table_name in self.table_key_cache:
      return self.table_key_cache[table_name]

    keys: dict[str, bool] | None = None
    target_file = self.root / self.table_path_rel(table_name)
    if target_file.exists():
      try:
        data = json.loads(target_file.read_text(encoding="utf-8"))
        flat: dict[str, bool] = {}
        self._flatten_keys(data, "", flat)
        keys = flat
      except Exception:
        keys = None
    else:
      subtables = self.get_subtables_for_domain(table_name)
      if subtables:
        merged: dict[str, bool] = {}
        for sub in subtables:
          sub_keys = self.get_table_keys(sub)
          if sub_keys is not None:
            merged.update(sub_keys)
        keys = merged

    self.table_key_cache[table_name] = keys
    return keys

  def _flatten_keys(self, data: Any, prefix: str, out: dict[str, bool]) -> None:
    """递归摊平 JSON 节点（中间路径与数组索引均标记为合法）。"""
    if prefix != "":
      out[prefix] = True
    if isinstance(data, dict):
      for k, v in data.items():
        seg = f"{prefix}/{k}" if prefix else str(k)
        self._flatten_keys(v, seg, out)
    elif isinstance(data, list):
      for i, item in enumerate(data):
        seg = f"{prefix}/{i}" if prefix else str(i)
        self._flatten_keys(item, seg, out)


def _collect_disk_domain_ids() -> list[str]:
  """收集 backend/domains/ 目录下除保留名以外的实际领域目录名。"""
  disk_ids: list[str] = []
  if DOMAINS_DIR.exists():
    for sub in DOMAINS_DIR.iterdir():
      if sub.is_dir() and sub.name not in ("contract_registry", "lifecycle", "version_governance"):
        disk_ids.append(sub.name)
  disk_ids.sort()
  return disk_ids


def _validate_manifest_ids(manifest: list[dict[str, Any]]) -> tuple[list[str], list[str], list[str]]:
  """从清单解析领域 ID 列表、重复项与缺失项。"""
  manifest_ids: list[str] = []
  duplicates: list[str] = []
  errors: list[str] = []
  for entry in manifest:
    entry_id = str(entry.get("id", ""))
    if not entry_id:
      errors.append("清单存在缺失 id 的条目")
      continue
    if entry_id in manifest_ids:
      duplicates.append(entry_id)
    else:
      manifest_ids.append(entry_id)
  manifest_ids.sort()
  return manifest_ids, duplicates, errors


def check_tc_arch_01(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-01: 领域目录集合与清单 id 集合双向一致（含 depends_on 引用完整性）。"""
  violations: list[str] = []
  if not ctx.manifest:
    violations.append("领域清单为空或解析失败: res://config/infrastructure/domains.json")
    return make_result("TC-ARCH-01: 领域目录集合与清单 id 集合双向一致", violations)

  disk_ids = _collect_disk_domain_ids()
  manifest_ids, duplicates, id_errors = _validate_manifest_ids(ctx.manifest)
  violations.extend(id_errors)

  for d in disk_ids:
    if d not in manifest_ids:
      violations.append(f"目录存在但清单未登记: backend/domains/{d}")
  for m in manifest_ids:
    if m not in disk_ids:
      violations.append(f"清单已登记但目录缺失: backend/domains/{m}")
  for dup in duplicates:
    violations.append(f"清单 id 重复: {dup}")

  manifest_id_set = set(manifest_ids)
  for entry in ctx.manifest:
    owner = str(entry.get("id", ""))
    for dep in entry.get("depends_on", []):
      if dep not in manifest_id_set:
        violations.append(f"depends_on 引用未登记领域: {owner} -> {dep}")

  return make_result("TC-ARCH-01: 领域目录集合与清单 id 集合双向一致", violations)


def _validate_entry_tables(entry: dict[str, Any], ctx: ArchitectureAuditContext, violations: list[str]) -> None:
  """校验单个领域条目的主配置表、子配置表与文案表物理存在性。"""
  eid = str(entry.get("id", ""))
  cfg = str(entry.get("config", ""))
  narr = str(entry.get("narrative", ""))
  sub_tables = entry.get("sub_tables", [])

  if not cfg:
    violations.append(f"{eid}: 清单缺少 config 表名")
  elif sub_tables:
    for sub in sub_tables:
      if not ctx.table_file_exists(sub):
        violations.append(f"{eid}: 子配置表缺失 {sub} -> res://{ctx.table_path_rel(sub)}")
  elif not ctx.table_file_exists(cfg):
    violations.append(f"{eid}: 配置表缺失 {cfg} -> res://{ctx.table_path_rel(cfg)}")

  if not narr:
    violations.append(f"{eid}: 清单缺少 narrative 表名")
  elif not ctx.table_file_exists(narr):
    violations.append(f"{eid}: 文案表缺失 {narr} -> res://{ctx.table_path_rel(narr)}")


def _check_domain_code_literals(eid: str, ctx: ArchitectureAuditContext, violations: list[str]) -> None:
  """扫描并断言特定领域 GDScript 源码中引用的配置表字面量是否均已落地。"""
  files = ctx.domain_gd_files.get(eid, [])
  scanned_literals: set[str] = set()
  for gd_file in files:
    _, code = ctx.gd_sources[gd_file]
    for m in RE_DOMAIN_LITERAL.finditer(code):
      scanned_literals.add(m.group(1))
    for mc in RE_TABLE_CONST.finditer(code):
      resolved = ctx.table_const_map.get(mc.group(1), "")
      if resolved.startswith("domains."):
        scanned_literals.add(resolved)

  for table in sorted(scanned_literals):
    exists = ctx.table_file_exists(table) or len(ctx.get_subtables_for_domain(table)) > 0
    if not exists:
      violations.append(f"{eid}: 代码引用了不存在的配置表 {table} -> res://{ctx.table_path_rel(table)}")


def check_tc_arch_02(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-02: 清单声明的配置表/文案表存在，且代码引用的 domains.* 字面量均有落地表。"""
  violations: list[str] = []

  for entry in ctx.manifest:
    eid = str(entry.get("id", ""))
    _validate_entry_tables(entry, ctx, violations)
    _check_domain_code_literals(eid, ctx, violations)

  return make_result("TC-ARCH-02: 配置表与文案表齐备且代码字面量全部落地", violations)


def _parse_registry_symbols(registry_body: str) -> list[str]:
  """从 get_all_test_classes() 返回数组体解析测试类符号列表。"""
  m_arr = re.search(r"return\s*\[(.*?)\]", registry_body, re.DOTALL)
  actual_symbols: list[str] = []
  if not m_arr:
    return actual_symbols
  for line in m_arr.group(1).splitlines():
    c = line.split("#")[0].strip()
    if not c:
      continue
    for item in c.split(","):
      s = item.strip()
      if s:
        actual_symbols.append(s)
  return actual_symbols


@dataclass(frozen=True, slots=True)
class EntryValidationContext:
  """测试套件条目校验上下文 (GOV-DAT-001)。"""

  registry_text: str
  registry_body: str
  body_start: int
  ctx: ArchitectureAuditContext
  violations: list[str]


def _validate_entry_test_registration(
  entry: dict[str, Any],
  vctx: EntryValidationContext,
) -> None:
  """校验单个清单条目的测试文件存在性、preload 预加载与函数注册。"""
  eid = str(entry.get("id", ""))
  test_path = str(entry.get("test", ""))
  symbol = str(entry.get("test_symbol", ""))
  if not test_path or not symbol:
    vctx.violations.append(f"{eid}: 清单缺少 test 或 test_symbol")
    return

  rel = test_path.replace(RES_PREFIX, "")
  if not (vctx.ctx.root / rel).exists():
    vctx.violations.append(f"{eid}: 测试文件缺失: {test_path}")
    return
  if f'preload("{test_path}")' not in vctx.registry_text:
    vctx.violations.append(f"{eid}: 测试文件未在注册表 preload: {test_path}")
  if vctx.body_start >= 0 and not re.search(rf"\b{re.escape(symbol)}\b", vctx.registry_body):
    vctx.violations.append(f"{eid}: 测试符号 {symbol} 未出现在 get_all_test_classes()")


def check_tc_arch_03(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-03: 测试文件存在、已在注册表 preload、已进 get_all_test_classes()，总数自洽。"""
  violations: list[str] = []
  if not REGISTRY_FILE.exists():
    violations.append(f"无法读取测试注册表: {RES_PREFIX}tests/test_registry.gd")
    return make_result("TC-ARCH-03: 测试套件注册完整且注册表条目数自洽", violations)

  registry_text = REGISTRY_FILE.read_text(encoding="utf-8")
  body_start = registry_text.find("static func get_all_test_classes")
  if body_start < 0:
    violations.append("注册表未找到函数: static func get_all_test_classes")
  registry_body = registry_text[body_start:] if body_start >= 0 else ""

  vctx = EntryValidationContext(
    registry_text=registry_text,
    registry_body=registry_body,
    body_start=body_start,
    ctx=ctx,
    violations=violations,
  )
  for entry in ctx.manifest:
    _validate_entry_test_registration(entry, vctx)

  for cc_path in ctx.cross_cutting_suites:
    if f'preload("{cc_path}")' not in registry_text:
      violations.append(f"横切测试套件未在注册表 preload: {cc_path}")

  actual_symbols = _parse_registry_symbols(registry_body)
  expected = len(ctx.manifest) + len(ctx.cross_cutting_suites)
  if len(actual_symbols) != expected:
    violations.append(
      f"注册表条目数不匹配: 期望 {expected}（清单 {len(ctx.manifest)} + 横切 {len(ctx.cross_cutting_suites)}），实际 {len(actual_symbols)}"
    )

  return make_result("TC-ARCH-03: 测试套件注册完整且注册表条目数自洽", violations)


def check_tc_arch_04(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-04: 业务代码禁止裸调用 Godot 全局 randf()/randi()/randomize()。"""
  violations: list[str] = []
  scanned = 0
  hits: set[str] = set()

  for gd_file in ctx.backend_files:
    if gd_file.name == RNG_IMPL_FILE:
      continue
    scanned += 1
    raw, _ = ctx.gd_sources[gd_file]
    code = strip_non_code(raw)
    hits.clear()
    for m in RANDOM_CALL_RE.finditer(code):
      fn = m.group(1)
      start = m.start()
      if start > 0 and code[start - 1] in IDENT_CHARS:
        continue
      if fn not in hits:
        hits.add(fn)
        rel = RES_PREFIX + gd_file.relative_to(ctx.root).as_posix()
        violations.append(f"{rel}: 禁用全局随机调用 {fn}()，请改用 DeterministicRNG")

  if scanned == 0:
    violations.append(f"未扫描到任何后端脚本: {RES_PREFIX}backend")

  return make_result("TC-ARCH-04: 业务代码零全局随机调用（确定性约定）", violations)


def check_tc_arch_05(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-05: README 中的领域计数与清单条目数一致。"""
  violations: list[str] = []
  expected = len(ctx.manifest)

  for doc in DOC_FILES:
    doc_path = ctx.root / doc
    res_doc = RES_PREFIX + doc
    if not doc_path.exists():
      violations.append(f"文档缺失: {res_doc}")
      continue

    text = doc_path.read_text(encoding="utf-8")
    matched = 0
    for pat in DOMAIN_COUNT_PATTERNS:
      for m in re.finditer(pat, text):
        matched += 1
        found = int(m.group(1))
        if found != expected:
          violations.append(f"{res_doc}: 领域计数 {found} 与清单条目数 {expected} 不一致（片段「{m.group(0).strip()}」）")
    if matched == 0:
      violations.append(f"{res_doc}: 未找到任何领域计数标记，文档已与清单脱钩")

  return make_result("TC-ARCH-05: 文档领域计数与清单条目数一致", violations)


def _validate_gd_config_calls(
  ctx: ArchitectureAuditContext,
  eid: str,
  gd_file: Path,
  violations: list[str],
) -> int:
  """校验单个 GDScript 源码中静态 GameConfig 调用的表与键真实存在。"""
  _, source = ctx.gd_sources[gd_file]
  rel_gd = "res://" + gd_file.relative_to(ctx.root).as_posix()
  checked = 0
  for m in CONFIG_CALL_RE.finditer(source):
    key = m.group(3)
    if is_dynamic_key(key):
      continue
    if m.group(1):
      table = m.group(1)
    else:
      const_name = m.group(2).split(".", 1)[1]
      table = ctx.table_const_map.get(const_name, "")
      if not table:
        continue
    checked += 1
    line = source[:m.start()].count("\n") + 1
    keys = ctx.get_table_keys(table)
    if keys is None:
      msg = f"{eid}: 配置表缺失或解析失败 {table} -> res://{ctx.table_path_rel(table)}（引用处 {rel_gd}:{line}）"
      if msg not in violations:
        violations.append(msg)
      continue
    if key not in keys:
      msg = f"{eid}: 表 {table} 缺少键 {key}（引用处 {rel_gd}:{line}）"
      if msg not in violations:
        violations.append(msg)
  return checked


def check_tc_arch_06(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-06: 代码读取的「表 + 键路径」必须在配置表中真实存在（覆盖领域/基础设施/前端）。"""
  violations: list[str] = []
  checked = 0

  for entry in ctx.manifest:
    eid = str(entry.get("id", ""))
    files = ctx.domain_gd_files.get(eid, [])
    for gd_file in files:
      checked += _validate_gd_config_calls(ctx, eid, gd_file, violations)
  for gd_file in ctx.infra_gd_files:
    checked += _validate_gd_config_calls(ctx, "infrastructure", gd_file, violations)
  for gd_file in ctx.frontend_gd_files:
    checked += _validate_gd_config_calls(ctx, "frontend", gd_file, violations)

  if checked == 0:
    violations.append("未扫描到任何静态配置键引用: res://backend/domains")

  return make_result("TC-ARCH-06: 代码读取的配置键在表中真实存在", violations)


RETIRED_COMPAT_SYMBOLS: tuple[str, ...] = (
  "dispatch_rewards_direct",
  "ActionCardDefinition",
  "_legacy_fallback",
  "allow_stateless_compat_for_unregistered_tokens",
  "stateless_compat_defaults",
  "_is_protected_request",
  "_dispatch_agent_action_compat",
  "migrate_push_error",
  "bind_dual_payload",
  "_legacy_channel_to_id",
  "HudStatusSnapshotDTO",
  "to_legacy_snapshot",
  "pull_basic_hud_snapshot",
  "allow_default_fallback",
  "should_allow_default_fallback",
  "unwired_policy",
  "require_explicit_save_slot",
  "item_template_id",
  "mod_tier",
  "_normalize_items",
  "_mock_town_facilities",
  "_mock_town_npcs",
  "_mock_territories",
  "_mock_sovereignty",
  "\"ALLOCATE_POTENTIAL\"",
  "\"REST_INN\"",
  "func exit_world(",
  "func init_gm_sandbox(",
  "\"is_safe\"",
)


def _check_legacy_deleted_files(ctx: ArchitectureAuditContext, violations: list[str]) -> None:
  """断言旧表与废弃定义文件已被物理删除。"""
  if (ctx.root / "config/descriptions/items.json").exists():
    violations.append("config/descriptions/items.json 必须彻底删除")
  if (ctx.root / "config/narratives/events.json").exists():
    violations.append("config/narratives/events.json 必须彻底删除")
  if (ctx.root / "backend/domains/magic_system/action_card_definition.gd").exists():
    violations.append("backend/domains/magic_system/action_card_definition.gd 必须彻底删除")
  if (ctx.root / "backend/domains/world_state/dto/hud_status_snapshot_dto.gd").exists():
    violations.append("backend/domains/world_state/dto/hud_status_snapshot_dto.gd 必须彻底删除")
  if "legacy_test_path" in MANIFEST_FILE.read_text(encoding="utf-8"):
    violations.append("domains.json 严禁残留 legacy_test_path 字段")


def _check_legacy_source_references(ctx: ArchitectureAuditContext, violations: list[str]) -> None:
  """断言前后端源码中无历史兼容别名、双轨字段与回退开关残留。"""
  for gd_file in [*ctx.backend_files, *ctx.frontend_gd_files]:
    _, code = ctx.gd_sources[gd_file]
    rel = RES_PREFIX + gd_file.relative_to(ctx.root).as_posix()
    for sym in RETIRED_COMPAT_SYMBOLS:
      if sym in code:
        violations.append(f"{rel}: 含有 {sym} 残留引用")


def check_tc_arch_07(ctx: ArchitectureAuditContext) -> dict[str, Any]:
  """TC-ARCH-07: 兼容层退役护栏断言（后端旧表/别名/直发/双路径/死配置彻底清零）。"""
  violations: list[str] = []
  _check_legacy_deleted_files(ctx, violations)
  _check_legacy_source_references(ctx, violations)

  tier_path = ctx.root / "backend/domains/item_namespace_registry/magic_ability_tier_resolver.gd"
  if tier_path.exists():
    _, t_code = ctx.gd_sources.get(tier_path, ("", ""))
    if "infer_tier_candidates(rank: int, registry: MagicTierRegistry = null)" in t_code:
      violations.append("magic_ability_tier_resolver.gd: infer_tier_candidates 必须移除 = null")

  band_path = ctx.root / "backend/domains/item_namespace_registry/magic_rank_band_resolver.gd"
  if band_path.exists():
    _, b_code = ctx.gd_sources.get(band_path, ("", ""))
    if "rank_to_band(rank: int, registry: MagicTierRegistry = null)" in b_code:
      violations.append("magic_rank_band_resolver.gd: rank_to_band 必须移除 = null")

  envelope_path = ctx.root / "backend/contracts/envelopes/unified_response_envelope_dto.gd"
  if envelope_path.exists():
    _, envelope_code = ctx.gd_sources.get(envelope_path, ("", ""))
    for retired_field in ("is_success", "\"payload\""):
      if retired_field in envelope_code:
        violations.append(f"unified_response_envelope_dto.gd: 严禁残留已退役响应信封别名 {retired_field}")

  return make_result("TC-ARCH-07: 兼容层退役护栏断言（后端旧表/别名/直发/双路径/死配置彻底清零）", violations)


def check_tc_arch_08(ctx: ArchitectureAuditContext) -> list[dict[str, Any]]:
  """TC-ARCH-08A & TC-ARCH-08B: 业务领域层严禁预加载基础设施层与引用外层状态栈。"""
  violations_a: list[str] = []
  violations_b: list[str] = []

  for gd_file in sorted(DOMAINS_DIR.rglob("*.gd")) if DOMAINS_DIR.exists() else []:
    _, content = ctx.gd_sources.get(gd_file, ("", ""))
    rel = RES_PREFIX + gd_file.relative_to(ctx.root).as_posix()
    if "res://backend/infrastructure/" in content:
      violations_a.append(f"{rel}: 领域层严禁包含 res://backend/infrastructure/ 依赖")

  solver_path = ctx.root / "backend/domains/account/account_slot_binding_solver.gd"
  if not solver_path.exists():
    violations_b.append("目标文件不存在: res://backend/domains/account/account_slot_binding_solver.gd")
  else:
    _, content = ctx.gd_sources.get(solver_path, ("", ""))
    if re.search(r"\bGameLoopStateStack\b", content):
      violations_b.append("account_slot_binding_solver.gd 严禁引用 GameLoopFSM 符号")

  return [
    make_result("TC-ARCH-08A: 全量业务领域严禁包含基础设施层预加载路径", violations_a),
    make_result("TC-ARCH-08B: 账号槽位解算器严禁引用 GameLoopFSM", violations_b),
  ]


def run_all_checks() -> tuple[bool, list[dict[str, Any]], str, float]:
  """运行全量 13 大架构合规性断言并统计耗时。"""
  t0 = time.perf_counter()
  ctx = ArchitectureAuditContext(ROOT)
  ctx.initialize()

  results: list[dict[str, Any]] = [
    check_tc_arch_01(ctx),
    check_tc_arch_02(ctx),
    check_tc_arch_03(ctx),
    check_tc_arch_04(ctx),
    check_tc_arch_05(ctx),
    check_tc_arch_06(ctx),
    check_tc_arch_07(ctx),
    *check_tc_arch_08(ctx),
    check_tc_arch_09(ctx, make_result),
    check_tc_arch_10(ctx, make_result, strip_comments),
    *check_tc_arch_11(ctx, make_result, strip_comments),
    check_tc_arch_12(ctx, make_result, strip_comments),
    check_tc_arch_13(ctx, make_result, strip_comments),
    check_tc_arch_14(ctx, make_result, strip_comments),
  ]

  elapsed = time.perf_counter() - t0
  total_domains = len(ctx.manifest) + len(ctx.cross_cutting_suites)
  domain_title = f"Domain {total_domains}: 架构护栏与领域清单一致性"
  all_passed = all(r["passed"] for r in results)
  return all_passed, results, domain_title, elapsed


def main() -> int:
  """命令行主入口。"""
  parser = argparse.ArgumentParser(description="WebGames 架构护栏原生静态审计引擎")
  parser.add_argument("--json", action="store_true", help="输出 JSON 格式聚合报告")
  args = parser.parse_args()

  all_passed, results, domain_title, elapsed = run_all_checks()

  if args.json:
    report = {
      "domain": domain_title,
      "all_passed": all_passed,
      "elapsed_sec": round(elapsed, 3),
      "results": results,
    }
    print(json.dumps(report, ensure_ascii=False, indent=2))
    return 0 if all_passed else 1

  print(f"[audit-arch] {domain_title}")
  for r in results:
    passed = r["passed"]
    print(f"  {'✔' if passed else '✖ BLOCK'} {r['test']}")
    if not passed:
      for v in r["violations"]:
        print(f"        - {v}")

  if all_passed:
    print("【审查结论】通过（架构护栏无违规）")
    return 0
  else:
    print("【审查结论】未通过（架构护栏存在违规项）")
    return 1


if __name__ == "__main__":
  sys.exit(main())
