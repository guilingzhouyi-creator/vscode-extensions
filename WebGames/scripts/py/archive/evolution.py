#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 全宗档案治理系统 (Archive · 长期演进归档引擎)
# 文件路径: WebGames/scripts/py/archive/evolution.py
# 架构定位: 已验收长期演进案卷封存控制器 (Long-Term Evolution Archival Controller)
# 依赖与触发: 触发方: archive_volume.py --evolution | 上游: docs/路线图/02_长期演进区 | 下游: docs/归档库/04_长期演进档案卷 | 运行时: Python 3.10+
# 职责说明: 识别并封存路线图总索引标注(已验收)的长期演进案卷，生成 EV 档号头块、共享附件与导航并委托索引同步
# 退出语义与设计依据: 退出码: 返回布尔执行状态 | 设计依据: 分层路线图治理与全宗档案规范 (GB/T 9705-2012)
# ------------------------------------------------------------------------------
# 用法示例:
#   from archive.evolution import archive_accepted_evolutions
# ==============================================================================
"""evolution.py — 长期演进区已验收案卷封存调度器。"""
from datetime import date, datetime
from pathlib import Path
import re
import subprocess
import sys

from archive.attachment import generate_volume_attachment, inject_att_pointer, inject_volume_navbars
from archive.constants import EV_ARCHIVE_DIR, LONG_TERM_DIR, ROADMAP_INDEX, build_header_template, resolve_responsible
from archive.evolution_sync import evol_num_of, sync_evolution_indexes
from archive.keywords import extract_keywords_from_stage_file
from archive.links import rebase_markdown_links
from archive.metadata import (
    minify_markdown_text,
    resolve_file_archive_date,
    resolve_file_formation_date,
    resolve_period_label,
    strip_existing_frontmatter,
)
from archive.verify import verify_stage_distinctness
from audit_common import KALAR_DEV_PREFIX, resolve_repo_root

ROOT = resolve_repo_root()


def discover_accepted_evolutions() -> list[Path]:
    """扫描 02_长期演进区 下在路线图总索引标注为 (已验收) 的案卷目录。"""
    if not LONG_TERM_DIR.exists() or not ROADMAP_INDEX.exists():
        return []
    rm_text = ROADMAP_INDEX.read_text(encoding="utf-8")
    accepted_nums = {
        int(m.group(1))
        for m in re.finditer(r"^###\s+.*?演进_(\d+)\s*:.*?\(已验收\)", rm_text, re.MULTILINE)
    }
    return sorted(
        [d for d in LONG_TERM_DIR.glob("演进_*") if d.is_dir() and evol_num_of(d) in accepted_nums],
        key=evol_num_of,
    )


def _build_ev_rename_registry(vols: list[Path]) -> dict[tuple[str, int], str]:
    """构建已验收长期演进案卷阶段文件名映射表。"""
    registry: dict[tuple[str, int], str] = {}
    for sv in vols:
        ev_id = f"EV{evol_num_of(sv):02d}"
        stages = sorted([f for f in sv.glob("*.md") if "阶段" in f.name and "ATT" not in f.name])
        for sf in stages:
            m = re.search(r"阶段(\d)_(.+)\.md$", sf.name)
            if m:
                s_num = int(m.group(1))
                registry[(sv.name, s_num)] = f"{KALAR_DEV_PREFIX}-{ev_id}-{s_num:03d}_阶段{s_num}_{m.group(2)}.md"
    return registry


def _archive_single_evolution_volume(
    sv: Path,
    today: str,
    annual_year: str,
    ev_registry: dict[tuple[str, int], str],
) -> None:
    """封存单个已验收长期演进案卷：迁入 04_长期演进档案卷、签发 EV 头块、生成 ATT 与导航栏。"""
    ev_id = f"EV{evol_num_of(sv):02d}"
    dst_vol = EV_ARCHIVE_DIR / sv.name
    dst_vol.mkdir(parents=True, exist_ok=True)
    att_name = f"{KALAR_DEV_PREFIX}-{ev_id}-ATT_附件_案卷共享契约与上下文.md"
    stages = sorted([f for f in sv.glob("*.md") if "阶段" in f.name and "ATT" not in f.name])
    template = build_header_template(annual_year, category_code="DEV-EV", category_label="技术研发·长期演进归档")

    for sf in stages:
        m = re.search(r"阶段(\d)_(.+)\.md$", sf.name)
        if not m:
            continue
        stage_num, stage_title = int(m.group(1)), m.group(2)
        piece = f"{stage_num:03d}"
        dst_file = dst_vol / f"{KALAR_DEV_PREFIX}-{ev_id}-{piece}_阶段{stage_num}_{stage_title}.md"
        sf.rename(dst_file)
        body = strip_existing_frontmatter(dst_file.read_text(encoding="utf-8"))
        body = rebase_markdown_links(body, sv, dst_vol, ev_registry)
        body, _ = inject_att_pointer(body, att_name)
        kws = extract_keywords_from_stage_file(dst_file, sv.name, stage_num, stage_title)
        header = template.format(
            archive_code=f"{KALAR_DEV_PREFIX}-{ev_id}-{piece}",
            st_id=ev_id,
            vol_name=sv.name,
            piece=piece,
            responsible=resolve_responsible(sv.name),
            stage_num=stage_num,
            stage_title=stage_title,
            formation_date=resolve_file_formation_date(dst_file),
            archive_date=resolve_file_archive_date(today),
            archive_period=resolve_period_label(datetime.now().hour),
            keywords=kws,
        )
        dst_file.write_text(minify_markdown_text(header + body), encoding="utf-8", newline="\n")

    if not any(sv.iterdir()):
        sv.rmdir()
    generate_volume_attachment(dst_vol, ev_id, sv.name, today, annual_year, category_code="DEV-EV")
    inject_volume_navbars(dst_vol, ev_id)


def archive_accepted_evolutions(apply: bool = False) -> bool:
    """将 02_长期演进区 中已验收的演进案卷全量归档至 04_长期演进档案卷。"""
    targets = discover_accepted_evolutions()
    if not targets:
        print("✨ 当前 02_长期演进区 无待归档的 (已验收) 演进案卷。")
        return True

    print(f"🔎 识别到 {len(targets)} 卷已验收长期演进案卷待归档（apply={apply}）:")
    for sv in targets:
        stages = sorted([f for f in sv.glob("*.md") if "阶段" in f.name and "ATT" not in f.name])
        ok, msg = verify_stage_distinctness(stages)
        if not ok:
            print(f"  ❌ {sv.name} 校验失败: {msg}")
            return False
        print(f"  · EV{evol_num_of(sv):02d} ({sv.name}) ➔ 4 阶段 + 1 ATT")

    if not apply:
        print("\n💡 当前为干跑预览模式 (Dry-Run)。请追加 `--apply` 执行长期演进案卷封存。")
        return True

    today = date.today().isoformat()
    annual_year = f"{datetime.now().year}年"
    EV_ARCHIVE_DIR.mkdir(parents=True, exist_ok=True)
    registry = _build_ev_rename_registry(targets)
    for sv in targets:
        _archive_single_evolution_volume(sv, today, annual_year, registry)

    ev_archived = sorted([d for d in EV_ARCHIVE_DIR.glob("演进_*") if d.is_dir()], key=evol_num_of)
    sync_evolution_indexes(ev_archived)

    res = subprocess.run([sys.executable, str(ROOT / "scripts" / "py" / "audit_docs.py")], capture_output=True, text=True, cwd=str(ROOT), check=False)
    print(res.stdout)
    if res.returncode != 0:
        print(res.stderr)
        print("  ❌ 长期演进归档后文档审计未通过，请依据报错核验！")
        return False
    print(f"🎉 成功归档 {len(targets)} 卷长期演进案卷至 04_长期演进档案卷（已通过 audit_docs 全量校验）！")
    return True
