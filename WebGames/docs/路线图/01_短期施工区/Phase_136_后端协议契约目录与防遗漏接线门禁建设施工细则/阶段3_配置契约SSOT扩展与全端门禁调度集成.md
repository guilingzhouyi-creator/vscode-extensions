# 施工细则：后端协议契约目录与防遗漏接线门禁建设 —— 阶段3：配置契约SSOT扩展与全端门禁调度集成

> 状态: 已验收 (Round 2 Completed)
> 施工开始日期: 2026-11-20（凌晨）

> [!NOTE]
> **【施工目标】** 完成 [`contracts.json`](../../../../config/infrastructure/contracts.json) 中全链路端点接线元数据（含待接前端端点的显式 `DEFERRED` 登记）、`core.json` 白名单策略同步，并将 `audit_protocol_wiring.py` 接入 [`audit_runner.py`](../../../../scripts/py/audit_runner.py) 并行门禁流水线与开发/CI 检查链路。
> 📍 **卷内快速直达**：[阶段1](阶段1_独立契约层目录规范与四向接线元数据设计.md) ｜ [阶段2](阶段2_后端契约目录迁移收口与四向防漏接门禁实现.md) ｜ **阶段3 (当前)** ｜ [阶段4](阶段4_全链路契约闭环与防漏接回归验收矩阵.md)

---

## 📌 第一性原理溯源指针

- **精准上游规范指针**: [contracts.json](../../../../config/infrastructure/contracts.json) · [core.json](../../../../config/domains/world_state/core.json) · [audit_runner.py](../../../../scripts/py/audit_runner.py) · [audit_event_channels.py](../../../../scripts/py/audit_event_channels.py)
- **核心不变量约束断言**: (1) `contracts.json` 新增 `endpoints` 或扩展 `protocol_flows` 时，必须保持 `$schema_version == 1`、`entry_count_expected == 49` 及 `ContractRegistryIndex` 既有 API 100% 向后兼容；(2) `audit_runner.py` 集成新门禁后保持 `.ps1`/`.sh` 双端参数与退出码完全一致（不放宽任何既有 `--strict` 阈值）；(3) 当前显式声明为暂不接前端的端点（如 `ESC_GET_MENU_STATE`、`ESC_PAUSE_GAME`、`GET_ACCOUNT_HOME_VIEW_MODEL`）必须以 `DEFERRED` 状态如实登记，不得伪造 `REQUIRED` 假调用。
- **工程化重构最高指示**: 配置即契约唯一真相源，门禁即持续约束执行器；任何阶段新增后端协议都必须在首次提交即通过总控门禁校验。

---

## 一、 配置改造与门禁接入方案 (Config SSOT & Gate Integration)

1. **`config/infrastructure/contracts.json` SSOT 扩展**:
   - 保持 `entries`（49 条映射）与 `infra_domains` 不破坏既有解析，扩展 `protocol_flows` 或同级 `endpoints` 清单，补齐每条动作的 `boundary_service`、`boundary_method`、`ui_wiring_policy` 与 `deferred_phase`。
   - 对照此前链路审查结论，诚实标定已实现但待前端接线的端点状态（如 ESC 菜单状态拉取/暂停/手动保存、`GET_ACCOUNT_HOME_VIEW_MODEL` 等为 `DEFERRED` 及目标阶段；已接线端点标定为 `REQUIRED`）。

2. **门禁与工程脚本联动集成**:
   - 在 `scripts/py/audit_runner.py` 注册 `audit_protocol_wiring.py` 任务，纳入 `audit-all.ps1` / `audit-all.sh` 默认并行任务池。
   - 若新增或调整 `scripts/` 参数或文档索引，同步验证 `audit_pair_parity.py`、`audit_script_comment.py`、`audit_arch_static.py` 与 `audit_event_channels.py` 无冲突或误报。

3. **编码与文档规范对齐**:
   - 编写 `backend/contracts/README.md` 简明使用规约（仅说明契约目录规则、加新接口 4 步检查单，避免脱离代码孤立写长篇说教），同步核查 `audit_docs.py` 与根工作区门禁。

---

## 二、 命令式施工执行清单 (Agent Execution Checklist)

- [x] **Step 3.1**: 扩展 `config/infrastructure/contracts.json` 端点接线元数据，并校验 `ContractRegistryIndex` 与既有测试全兼容。
- [x] **Step 3.2**: 核对 `config/domains/world_state/core.json` 与 `contracts.json`、`BackendProtocolCatalog` 三方策略完全一致。
- [x] **Step 3.3**: 将 `audit_protocol_wiring.py` 挂载至 `scripts/py/audit_runner.py` 任务列表并确认总任务数更新。
- [x] **Step 3.4**: 添加 `backend/contracts/README.md` 规范说明，校验全库注释与路径规则无违规。

---

## 三、 阶段3 配置与门禁集成验收矩阵 (DoD Matrix)

| 检验项 ID | 校验目标 | 验证输入 | 预期输出断言 |
| :--- | :--- | :--- | :--- |
| `DOD-P136-S3-01` | `contracts.json` 扩展向后兼容 | 运行既有 `test_contract_registry_pipeline.gd` | `TC-CT-*` 全量断言通过，49 条 `entries` 零影响 |
| `DOD-P136-S3-02` | 并行总控门禁集成通过 | `pwsh -File WebGames/scripts/ps1/audit-all.ps1` | 新挂载的 `audit_protocol_wiring` 出现在调度报告且 `[PASS]` |
| `DOD-P136-S3-03` | 待接线端点清单透明化 | 输出 `audit_protocol_wiring.py` `DEFERRED` 摘要 | 精确列出暂未接前端的端点及所属后续阶段，无遗漏也无误报 |
