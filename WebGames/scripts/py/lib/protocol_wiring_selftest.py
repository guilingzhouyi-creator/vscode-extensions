#!/usr/bin/env python3
# ==============================================================================
# 模块归属: 工程效能与质量门禁 (Tooling · 协议接线对抗自检夹具)
# 文件路径: WebGames/scripts/py/lib/protocol_wiring_selftest.py
# 架构定位: 协议四向防漏接静态门禁沙盒夹具构建与对抗反证自检模块
# 依赖与触发: 触发方: audit_protocol_wiring.py --self-test / selftest_adversarial_guards.py | 上游: protocol_wiring_checks | 下游: 测试失败列表 | 运行时: Python 3.10+
# 职责说明: 在临时目录构造最小合规四向工程并注入 4 类典型漏接缺陷，验证门禁 100% 精准拦截
# 退出语义与设计依据: 工具库模块，无进程退出码 | 设计依据: 门禁工具对抗性反证与零退化自检约束
# ------------------------------------------------------------------------------
# 用法示例:
#   from lib.protocol_wiring_selftest import run_adversarial_selftest
# ==============================================================================
"""协议四向防漏接门禁对抗性沙盒自检模块。"""

from __future__ import annotations
from pathlib import Path
import json
import tempfile

from lib.protocol_wiring_checks import run_protocol_wiring_audit


def _create_minimal_sandbox_fixture(root: Path) -> None:
    """构造可通过四向校验的最小沙盒工程夹具。"""
    (root / "backend" / "contracts" / "protocols").mkdir(parents=True, exist_ok=True)
    (root / "backend" / "contracts" / "endpoints").mkdir(parents=True, exist_ok=True)
    (root / "backend" / "domains" / "account" / "services").mkdir(parents=True, exist_ok=True)
    (root / "config" / "domains" / "world_state").mkdir(parents=True, exist_ok=True)
    (root / "config" / "infrastructure").mkdir(parents=True, exist_ok=True)
    (root / "frontend" / "domain_boundary" / "interfaces").mkdir(parents=True, exist_ok=True)
    (root / "frontend" / "domain_boundary" / "services").mkdir(parents=True, exist_ok=True)
    (root / "frontend" / "domain_boundary" / "mocks").mkdir(parents=True, exist_ok=True)
    (root / "frontend" / "views").mkdir(parents=True, exist_ok=True)

    (root / "backend" / "contracts" / "protocols" / "account_protocol.gd").write_text(
        'class_name AccountProtocol\nconst DOMAIN: String = "account"\nconst ACTION_LOGIN: String = "LOGIN_LOCAL"\n',
        encoding="utf-8",
    )
    (root / "backend" / "contracts" / "endpoints" / "backend_protocol_catalog.gd").write_text(
        'class_name BackendProtocolCatalog\nstatic func _build(list: Array) -> void:\n'
        '\t_add_entry(list, AccountProtocol.DOMAIN, AccountProtocol.ACTION_LOGIN, "LINK_01", "ANONYMOUS_ALLOWED", "HUMAN_ONLY", "auth", "login_async", "REQUIRED", "")\n',
        encoding="utf-8",
    )
    (root / "backend" / "domains" / "account" / "services" / "account_protocol_handler.gd").write_text(
        'static func dispatch(request) -> void:\n\tmatch request.action_type:\n\t\tAccountProtocol.ACTION_LOGIN:\n\t\t\tpass\n',
        encoding="utf-8",
    )
    (root / "config" / "infrastructure" / "contracts.json").write_text(
        json.dumps(
            {
                "endpoints": [
                    {
                        "domain": "account",
                        "action_type": "LOGIN_LOCAL",
                        "link_id": "LINK_01",
                        "auth_policy": "ANONYMOUS_ALLOWED",
                        "actor_policy": "HUMAN_ONLY",
                        "boundary_service": "auth",
                        "boundary_method": "login_async",
                        "ui_wiring_policy": "REQUIRED",
                        "deferred_phase": "",
                    }
                ]
            }
        ),
        encoding="utf-8",
    )
    (root / "config" / "domains" / "world_state" / "core.json").write_text(
        json.dumps(
            {
                "esc_menu": {"allowed_actions": []},
                "dispatcher": {"anonymous_allowed_actions": ["LOGIN_LOCAL"]},
            }
        ),
        encoding="utf-8",
    )
    (root / "frontend" / "domain_boundary" / "service_container.gd").write_text(
        "class_name ServiceContainer\nfunc auth() -> IAuthService:\n\treturn null\n",
        encoding="utf-8",
    )
    for sub in ("interfaces/i_auth_service.gd", "services/real_auth_service.gd", "mocks/mock_auth_service.gd"):
        (root / "frontend" / "domain_boundary" / sub).write_text(
            "func login_async() -> void:\n\tpass\n", encoding="utf-8"
        )
    (root / "frontend" / "views" / "login_view.gd").write_text(
        "func on_click() -> void:\n\tauth_service.login_async()\n", encoding="utf-8"
    )


def run_adversarial_selftest() -> list[str]:
    """执行四向防漏接门禁对抗性自检，验证 4 类漏接缺口 100% 被精准阻断。"""
    failures: list[str] = []

    with tempfile.TemporaryDirectory() as td1:
        root1 = Path(td1)
        _create_minimal_sandbox_fixture(root1)
        (root1 / "backend" / "domains" / "account" / "services" / "account_protocol_handler.gd").write_text(
            'static func dispatch(request) -> void:\n\tmatch request.action_type:\n\t\t"LOGIN_LOCAL":\n\t\t\tpass\n\t\t"SECRET_BLACK_ACTION":\n\t\t\tpass\n',
            encoding="utf-8",
        )
        rules1 = {item["rule"] for item in run_protocol_wiring_audit(root1).violations}
        if "HANDLER-UNDECLARED-ENDPOINT" not in rules1:
            failures.append(f"未拦截后端未登记动作分支: {rules1}")

    with tempfile.TemporaryDirectory() as td2:
        root2 = Path(td2)
        _create_minimal_sandbox_fixture(root2)
        (root2 / "config" / "domains" / "world_state" / "core.json").write_text(
            json.dumps({"esc_menu": {"allowed_actions": []}, "dispatcher": {"anonymous_allowed_actions": []}}),
            encoding="utf-8",
        )
        rules2 = {item["rule"] for item in run_protocol_wiring_audit(root2).violations}
        if "CONFIG-ANON-ACTION-MISSING" not in rules2:
            failures.append(f"未拦截 core.json 匿名动作漏配: {rules2}")

    with tempfile.TemporaryDirectory() as td3:
        root3 = Path(td3)
        _create_minimal_sandbox_fixture(root3)
        (root3 / "frontend" / "domain_boundary" / "services" / "real_auth_service.gd").write_text(
            "# empty adapter\n", encoding="utf-8"
        )
        rules3 = {item["rule"] for item in run_protocol_wiring_audit(root3).violations}
        if "BOUNDARY-REAL-METHOD-MISSING" not in rules3:
            failures.append(f"未拦截 Real*Service 边界方法缺失: {rules3}")

    with tempfile.TemporaryDirectory() as td4:
        root4 = Path(td4)
        _create_minimal_sandbox_fixture(root4)
        (root4 / "frontend" / "views" / "login_view.gd").write_text(
            "# no caller in views\n", encoding="utf-8"
        )
        rules4 = {item["rule"] for item in run_protocol_wiring_audit(root4).violations}
        if "WIRING-REQUIRED-UNWIRED" not in rules4:
            failures.append(f"未拦截 REQUIRED 端点前端零消费漏接: {rules4}")

    return failures
