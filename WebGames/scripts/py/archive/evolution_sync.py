#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 全宗档案治理系统 (Archive · 长期演进索引同步)
# 文件路径: WebGames/scripts/py/archive/evolution_sync.py
# 架构定位: 长期演进归档索引与总目录同步助手 (Evolution Metadata Synchronizer)
# 依赖与触发: 触发方: archive/evolution.py | 上游: 04_长期演进档案卷 | 下游: 归档库索引与路线图总索引 | 运行时: Python 3.10+
# 职责说明: 负责刷新长期演进档案卷 README、全宗总目录元数据库、归档库总览及路线图双区索引状态
# 退出语义与设计依据: 退出码: 纯同步函数无独立退出码 | 设计依据: 全宗档案单源元数据同步契约
# ------------------------------------------------------------------------------
# 用法示例:
#   from archive.evolution_sync import sync_evolution_indexes
# ==============================================================================
"""evolution_sync.py — 长期演进档案卷目录、全宗元数据库与路线图索引同步引擎。"""
from pathlib import Path
import re

from archive.constants import (
    ARCHIVE_README,
    EV_ARCHIVE_DIR,
    LONG_TERM_DIR,
    MASTER_CATALOG,
    ROADMAP_INDEX,
)
from archive.keywords import count_archived_inventory
from archive.metadata import ArchiveRecordDTO, minify_markdown_text
from audit_common import KALAR_DEV_PREFIX


def evol_num_of(vol_dir: Path) -> int:
    """从长期演进目录名提取演进序号（演进_NN_ 约定）。"""
    matched = re.match(r"演进_(\d+)_", vol_dir.name)
    return int(matched.group(1)) if matched else 0


def _sync_ev_archive_readme(ev_vols: list[Path]) -> None:
    """生成或刷新 docs/归档库/04_长期演进档案卷/README.md 卷册索引。"""
    EV_ARCHIVE_DIR.mkdir(parents=True, exist_ok=True)
    tree_lines = ["docs/归档库/04_长期演进档案卷/"]
    last_index = len(ev_vols) - 1
    for idx, vol in enumerate(ev_vols):
        branch = "└──" if idx == last_index else "├──"
        tree_lines.append(f"{branch} {vol.name}/")
    link_lines = [
        f"* **EV{evol_num_of(vol):02d}**：[{vol.name}]({vol.name}/)"
        for vol in ev_vols
    ]
    sections = [
        "# 长期演进归档卷 (Long-Term Strategic Evolution Archive Volumes · DEV-EV)",
        "",
        "> [!NOTE]",
        "> 本档案卷用于集中封存已完成全部阶段交付与验收的长期战略演进案卷（从 `docs/路线图/02_长期演进区/` 移交归档）。",
        "> 档号类别：`DEV-EV`，标准档号编制结构为 `KALAR-DEV-2026-EV{NN}-{PPP}`。",
        "",
        "---",
        "",
        "## 🏛️ 一、 已归档长期演进案卷目录结构",
        "",
        "```",
        "\n".join(tree_lines),
        "```",
        "",
        "## 📂 二、 卷册直达清单",
        "",
        "\n".join(link_lines),
        "",
    ]
    readme_text = "\n".join(sections)
    target = EV_ARCHIVE_DIR / "README.md"
    target.write_text(minify_markdown_text(readme_text), encoding="utf-8", newline="\n")


def _build_master_preamble(cat_counts: dict[str, int], total_vols: int, total_pieces: int, cycle_count: int) -> str:
    """组装全宗档案总目录的档案总量口径声明段落。"""
    rm_count = cat_counts.get("DEV-RM", 0)
    fe_count = cat_counts.get("DEV-FE", 0)
    st_count = cat_counts.get("DEV-ST", 0)
    ev_count = cat_counts.get("DEV-EV", 0)
    prefix = KALAR_DEV_PREFIX
    return (
        f"> **档案总量**：**{total_vols} 大案卷"
        f"（后端 RM01~{rm_count:02d} + 前端 FE01~{fe_count:02d}"
        f" + 短期 ST01~{st_count:02d} + 长期演进 EV01~{ev_count:02d}）、{total_pieces} 件**。"
        f"已归档口径：**后端 {rm_count} 卷 {rm_count * 4} 件已全量封存**"
        f"于 `01_施工路线图档案卷/`（档号 `{prefix}-RM01~RM{rm_count:02d}`）；"
        f"**前端 {fe_count} 卷 {fe_count * 4} 件已全量封存**"
        f"于 `02_前端施工档案卷/`（档号 `{prefix}-FE01~FE{fe_count:02d}`）；"
        f"**短期施工已封存 {cycle_count} 个周期共 {st_count} 卷 {st_count * 4} 件正件"
        f" + {st_count} 件共享上下文附件**于 `03_短期施工档案卷/`（档号 `{prefix}-ST01~ST{st_count:02d}`）；"
        f"**长期演进已归档 {ev_count} 卷 {ev_count * 4} 件正件"
        f" + {ev_count} 件共享上下文附件**于 `04_长期演进档案卷/`（档号 `{prefix}-EV01~EV{ev_count:02d}`）。"
        "题名列只含阶段主题，卷题由案卷号与直达链接路径承载——"
        "**Agent 定位文件请用 `scripts/py/audit_docs.py --manifest` 单行 grep 或路径 glob，勿通读本表**。\n"
    )


def _collect_new_catalog_rows(ev_vols: list[Path], cat_text: str) -> list[str]:
    """扫描尚未登记的 EV 档案与附件行，生成总表 Markdown 增量行。"""
    existing = set(re.findall(r"`(KALAR-DEV-\d{4}-EV\d{2,3}-[A-Z0-9]+)`", cat_text))
    data_lines = [
        ln for ln in cat_text.splitlines()
        if ln.startswith("|")
        and not ln.startswith("| 序号")
        and not ln.startswith("| :---")
    ]
    seq = len(data_lines)
    rows: list[str] = []
    for vol in ev_vols:
        ev_id = f"EV{evol_num_of(vol):02d}"
        att_files = list(vol.glob("*ATT*.md"))
        att_code = f"{KALAR_DEV_PREFIX}-{ev_id}-ATT"
        if att_files and att_code not in existing:
            seq += 1
            rel_att = f"04_长期演进档案卷/{vol.name}/{att_files[0].name}"
            row = ArchiveRecordDTO.from_file(att_files[0], seq, rel_att)
            rows.append(row.to_markdown_row())
        stages = sorted([
            f for f in vol.glob("*.md")
            if "阶段" in f.name and "ATT" not in f.name
        ])
        for sf in stages:
            matched = re.search(rf"{KALAR_DEV_PREFIX}-({ev_id}-\d{{3}})", sf.name)
            if not matched:
                continue
            stage_code = f"{KALAR_DEV_PREFIX}-{matched.group(1)}"
            if stage_code in existing:
                continue
            seq += 1
            rel_stage = f"04_长期演进档案卷/{vol.name}/{sf.name}"
            row = ArchiveRecordDTO.from_file(sf, seq, rel_stage)
            rows.append(row.to_markdown_row())
    return rows


def _sync_archive_hub_and_catalog(ev_vols: list[Path]) -> None:
    """同步 归档库/README.md 与卡拉尔全宗档案总目录元数据库。"""
    cat_counts, total_vols, total_pieces = count_archived_inventory(force_refresh=True)
    ev_c = cat_counts.get("DEV-EV", 0)
    st_dir = EV_ARCHIVE_DIR.parent / "03_短期施工档案卷"
    st_cycles = sorted(st_dir.glob("第*期_*"))

    if MASTER_CATALOG.exists():
        cat_text = MASTER_CATALOG.read_text(encoding="utf-8")
        if "`DEV-EV`" not in cat_text:
            cat_text = cat_text.replace(
                "`DEV-ST` (短期施工周期归档)",
                "`DEV-ST` (短期施工周期归档) / `DEV-EV` (长期演进归档)",
            )
        preamble = _build_master_preamble(cat_counts, total_vols, total_pieces, len(st_cycles))
        cat_text = re.sub(r"> \*\*档案总量\*\*：\*\*\d+ 大案卷.*?\n", preamble, cat_text)
        heading = f"## 📊 全宗技术档案检索总表 ({total_vols} 大案卷 · {total_pieces} 件)\n"
        cat_text = re.sub(r"## 📊 全宗.*?技术档案检索总表.*?\n", heading, cat_text)
        rows = _collect_new_catalog_rows(ev_vols, cat_text)
        if rows:
            cat_text = cat_text.rstrip("\n") + "\n" + "\n".join(rows) + "\n"
        MASTER_CATALOG.write_text(minify_markdown_text(cat_text), encoding="utf-8", newline="\n")

    if ARCHIVE_README.exists():
        arch_text = ARCHIVE_README.read_text(encoding="utf-8")
        if "`DEV-EV`" not in arch_text:
            ev_row = (
                "| **`DEV-EV`** | 技术研发·长期演进归档类 (Evolution) | "
                f"已验收长期演进战略方案（EV01~EV{ev_c:02d} 共 {ev_c * 4} 正件 + {ev_c} 附件）归档 |\n"
                "| **`DEV-ST`** |"
            )
            arch_text = arch_text.replace("| **`DEV-ST`** |", ev_row)
        ev_bullet = (
            "* 🛡️ **04 长期演进档案卷**：[04_长期演进档案卷/](04_长期演进档案卷)"
            f"（收录已验收的 {ev_c} 卷长期战略演进案卷，KALAR-DEV-2026-EV01~EV{ev_c:02d} 档号）"
        )
        if "04_长期演进档案卷" not in arch_text:
            arch_text = arch_text.rstrip("\n") + "\n" + ev_bullet + "\n"
        else:
            arch_text = re.sub(
                r"\* 🛡️ \*\*04 长期演进档案卷\*\*：.*?(?:\n|$)",
                ev_bullet + "\n",
                arch_text,
            )
        ARCHIVE_README.write_text(minify_markdown_text(arch_text), encoding="utf-8", newline="\n")


def _sync_roadmap_docs_after_evolution(archived_vols: list[Path]) -> None:
    """清理 路线图总索引.md 与 02_长期演进区/README.md 中已归档演进条目并挂接归档指针。"""
    cat_counts, total_vols, total_pieces = count_archived_inventory(force_refresh=True)
    rm_c = cat_counts.get("DEV-RM", 0)
    fe_c = cat_counts.get("DEV-FE", 0)
    st_c = cat_counts.get("DEV-ST", 0)
    ev_c = cat_counts.get("DEV-EV", 0)
    archived_names = {v.name for v in archived_vols}
    archived_nums = {evol_num_of(v) for v in archived_vols}

    if ROADMAP_INDEX.exists():
        rm_text = ROADMAP_INDEX.read_text(encoding="utf-8")
        for num in sorted(archived_nums):
            rm_text = re.sub(
                rf"\n###[^\n]*\b演进_{num:02d}\b[^\n]*\n(?:- \[[^\n]+\n)*",
                "\n",
                rm_text,
            )
        summary_line = (
            f"> 全域 **{total_vols} 大已验收历史案卷"
            f"（后端{rm_c}卷 + 前端{fe_c}卷 + 短期已归档{st_c}卷 + 长期演进{ev_c}卷）** "
            "已全量归入国家标准技术档案库：👉 [卡拉尔全宗档案总目录与元数据库.md](../归档库/卡拉尔全宗档案总目录与元数据库.md)。\n"
        )
        rm_text = re.sub(r"> 全域 \*\*\d+ 大已验收历史案卷.*?\n", summary_line, rm_text)
        ev_ptr = (
            f"* 🛡️ **04 长期演进档案卷 (EV01~EV{ev_c:02d})**："
            f"已完成验收封存的 {ev_c} 卷长期战略演进案卷（共 {ev_c * 4} 阶段正件 + {ev_c} 件共享附件）"
            "已全量归档于 [04_长期演进档案卷/](../归档库/04_长期演进档案卷/)；\n"
        )
        if "* 🛡️ **04 长期演进档案卷" in rm_text:
            rm_text = re.sub(r"\* 🛡️ \*\*04 长期演进档案卷.*?\n", ev_ptr, rm_text)
        else:
            rm_text = rm_text.replace("* 📦 **03 短期施工档案卷", ev_ptr + "* 📦 **03 短期施工档案卷")
        rm_text = re.sub(
            r"（收录 \d+ 大案卷 \d+ 件标准化技术细则元数据）",
            f"（收录 {total_vols} 大案卷 {total_pieces} 件标准化技术细则元数据）",
            rm_text,
        )
        ROADMAP_INDEX.write_text(minify_markdown_text(rm_text), encoding="utf-8", newline="\n")

    lt_readme = LONG_TERM_DIR / "README.md"
    if lt_readme.exists():
        raw_lines = lt_readme.read_text(encoding="utf-8").splitlines()
        kept_lines = [ln for ln in raw_lines if not any(n in ln for n in archived_names)]
        body = "\n".join(kept_lines).rstrip("\n")
        vol_links = [
            f"* **EV{evol_num_of(v):02d}**：[{v.name}](../../归档库/04_长期演进档案卷/{v.name}/)"
            for v in archived_vols
        ]
        archive_section = (
            "\n\n## 🏛️ 三、 已验收移交归档案卷（04_长期演进档案卷）\n\n"
            "> 以下长期演进案卷已完成全部阶段交付与验收，已全量移交归档库 `DEV-EV` 保管：\n\n"
            + "\n".join(vol_links)
            + "\n"
        )
        if "## 🏛️ 三、" in body:
            body = re.sub(r"\n+## 🏛️ 三、.*", archive_section, body, flags=re.DOTALL)
        else:
            body += archive_section
        lt_readme.write_text(minify_markdown_text(body), encoding="utf-8", newline="\n")


def sync_evolution_indexes(ev_archived: list[Path]) -> None:
    """统一刷新长期演进归档 README、全宗总目录、归档库与路线图总索引。"""
    _sync_ev_archive_readme(ev_archived)
    _sync_archive_hub_and_catalog(ev_archived)
    _sync_roadmap_docs_after_evolution(ev_archived)
