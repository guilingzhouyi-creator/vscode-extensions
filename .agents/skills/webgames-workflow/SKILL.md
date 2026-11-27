---
name: webgames-workflow
description: >-
  【触发：fix/spawn/lag/alloc/Godot/GDScript/config】GameConfig SSOT, apply_snapshot decoupling, zero loop alloc, adapters & canary.
---

# webgames-workflow — Godot 4.7 Headless Domain Decoupling & `GameConfig`

Governs `WebGames/` headless simulation, `GameConfig` SSOT, `apply_snapshot` view injection, object-pool zero loop alloc (`ADV-PRF-002`), and static AST gates.

> [!IMPORTANT]
> **Non-Web Native Godot Boundary**: `WebGames/` is a **standalone Godot 4.7 & GDScript engine** — never introduce DOM, HTML, CSS, browser APIs, or JS/TS.

<!-- SKILL-LINKS:BEGIN -->
- **联动**：— → **本技能** → [algorithmic-operator-engineering](../algorithmic-operator-engineering/SKILL.md)（并行 `coding-craft`、`complexity-budget`、`constraint-driven-development`、`interaction-design-physics`；Godot Game Engine（领域入口））
- **专员**：原型 `game-engine`：`wg-construct`、`wg-review`
<!-- SKILL-LINKS:END -->

## 1. Two-Round Delivery & Four-Stage Dossier (`WebGames/docs/路线图/`)

1. **Short-Term Zone (`01_短期施工区/`) — Round 1 (Blueprint Only)**: Check sequence continuity, author the 4 files (`001_数据契约与实体定义.md`, `002_业务逻辑实现与状态机流转.md`, `003_全域配置驱动与泛化路由接入.md`, `004_全量回归验收与防复发门禁测试矩阵.md` per [four-stage-blueprint-template.md](templates/four-stage-blueprint-template.md); no extra `README.md`/scratch), await user approval before GDScript.
2. **Short-Term Zone — Round 2 (Build & Archive)**: Implement stages 1–4, pass static AST & Godot tests, update [路线图总索引.md](../../../WebGames/docs/路线图/路线图总索引.md), archive every 10 dossiers into `03_短期施工档案卷/`.
3. **Long-Term Evolution Zone (`02_长期演进区/`) — Explicit Authorization**: Never touch `演进_NN_*` without explicit authorization; gate progressive adapters (`ADV-DEC-002`, `ADV-SIM-002`), dual-mode canary switches (`ADV-CAN-001`), chronicle scrubbers, and `.kmod` sandboxes (`ADV-MOD-001`) per [progressive-adapters-and-canary-ops.md](references/progressive-adapters-and-canary-ops.md).

## 2. `GameConfig`, Snapshots, Pool Zero-Alloc (`ADV-PRF-002`) & MOD SDK

| Layer | Mandatory Contract | Blocked Anti-Patterns |
| :--- | :--- | :--- |
| **`GameConfig` & RNG** | `GameConfig.get_*` / `GameConfig.msg` from `config/domains/<domain>/core.json`; `DeterministicRNG` (`ADV-RNG-001`) | Scattered root configs; bare `randf()` / `randi()` |
| **Persistence & SDK** | `AccountDiskRepository` atomic writes, `AccountSessionStore`/`WorldGateway` recovery; `sync_mod_sdk.py` $\to$ `mods/core_sdk/` verified by `audit_sdk_sync.py` | Unsynced SDK contracts ([SPECIFICATION](../../../WebGames/mod_sdk/docs/SPECIFICATION.md), [AGENT_INTERACTION](../../../WebGames/mod_sdk/docs/AGENT_INTERACTION.md), [COMPANION_PROTOCOL](../../../WebGames/mod_sdk/docs/COMPANION_PROTOCOL.md), [TOTAL_CONVERSION_SPEC](../../../WebGames/mod_sdk/docs/TOTAL_CONVERSION_SPEC.md), [ART_AND_ASSETS_GUIDE](../../../WebGames/mod_sdk/docs/ART_AND_ASSETS_GUIDE.md)) |
| **Views (`frontend/views/**`)** | Strongly typed subview refs (`var _overview_view: OverviewView`); push state only via `apply_snapshot(snapshot: Dictionary) -> void` or `IVisualPresentationAdapter` (`ADV-DEC-002`) | View math/RNG; direct backend solver reads; presentation feedback mutating `SimCore` |
| **Loop Alloc (`ADV-PRF-002`)** | Pool entities via `reset_state()`, 32-slot RingBuffers, in-place array/dict reuse | `.new()` in `_process` / `_physics_process` / hot loops |
| **Headless Tests & Channels** | `audit_arch_static.py`; `audit_event_channels.py`; Stage 1 seed oracle (`ADV-SIM-002`); `tests/unit/{domains,frontend,infrastructure}/` (`TestCase`) in `domains.json` & `test_registry.gd`; `AgentAsyncDispatcher` `Mutex` + `pump()`/`flush()`/`teardown()` | Unregistered tests; orphan event channels; unleaked async worker cleanup |

---

## 3. Verification & JIT Assets

```bash
python WebGames/scripts/py/audit_arch_static.py && python WebGames/scripts/py/audit_sdk_sync.py && python WebGames/scripts/py/audit_event_channels.py
pwsh -File WebGames/scripts/ps1/check-gdscript.ps1 && pwsh -File WebGames/scripts/ps1/test-run.ps1 && pwsh -File WebGames/scripts/ps1/audit-all.ps1
```

- [godot-architecture-non-web.md](references/godot-architecture-non-web.md): 3-layer decoupling, `IVisualPresentationAdapter` (`ADV-DEC-002`), non-Web boundary & `ADV-PRF-002` `reset_state()` pools.
- [progressive-adapters-and-canary-ops.md](references/progressive-adapters-and-canary-ops.md): 4-stage visual adapters, hybrid bridge, `ADV-CAN-001` canary gates, chronicle scrubbers & `.kmod` sandboxes.
- [tab_view_controller_skeleton.gd](templates/tab_view_controller_skeleton.gd) / [test_case_skeleton.gd](templates/test_case_skeleton.gd) / [presentation_adapter_contract_skeleton.gd](templates/presentation_adapter_contract_skeleton.gd): Typed view, `TestCase` & adapter scaffolds ([GD老练风格硬性规范标准.md](../../../WebGames/docs/模板/GD老练风格硬性规范标准.md)).
