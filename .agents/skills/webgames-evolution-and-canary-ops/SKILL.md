---
name: webgames-evolution-and-canary-ops
description: >-
  【触发：隔离/联调/验收/stage/dirty/Godot/JSON】Govern WebGames explicit-auth evolution, 4-stage visual adapters, dual-mode canary ops, chronicle DLC pipelines, and signed .kmod sandboxes.
---

# webgames-evolution-and-canary-ops — Progressive Adapters, Canary Ops & Chronicle DLC

Governs long-term `WebGames/` scaling across four progressive visual presentation tiers, hybrid render bridge ABI isolation, fail-closed single/multiplayer canary rollouts, anonymized chronicle extraction, and declarative `.kmod` creator sandboxes.

> [!IMPORTANT]
> **Explicit Authorization Boundary (`02_长期演进区/`)**: Every `演进_NN_*` dossier requires explicit user authorization before creation or structural mutation, and every runtime experiment must stay gated behind fail-closed canary switches (`ADV-CAN-001`).

<!-- SKILL-LINKS:BEGIN -->
## 联动技能

> 生成自 `scripts/common/skill-registry.json`，禁止手改；完整联动卡片见 `docs/skill-catalog.md`。

- **链路**：[webgames-workflow](../webgames-workflow/SKILL.md) → **本技能** → [algorithmic-operator-engineering](../algorithmic-operator-engineering/SKILL.md)；并行支援 `coding-craft`、`complexity-budget`、`constraint-driven-development`、`debugging-and-error-recovery`。
- **领域**：Godot Game Engine（链上第 2 步）
- **协作专员**：原型 `game-engine`：`wg-construct`、`wg-review`、`wg-refactor`、`wg-explore`
- **何时联动**：Build progressive visual adapters or hybrid render bridge with seed oracle parity → `webgames-workflow` + `webgames-evolution-and-canary-ops` + `test-benchmark-engineering`；Roll out dual-mode canary switches, chronicle DLC scrubbers or .kmod sandboxes → `webgames-evolution-and-canary-ops` + `state-concurrency-and-crash-recovery` + `constraint-driven-development`
<!-- SKILL-LINKS:END -->

## 1. Progressive Presentation Adapters & Hybrid Bridge (`ADV-DEC-002` / `ADV-SIM-002`)

1. **Four-Tier Adapter Ladder ([演进 05](../../../WebGames/docs/路线图/02_长期演进区/演进_05_四阶渐进表现适配与可插拔混合渲染桥架构/阶段1_表现适配契约与无头增量快照边界设计.md))**: Advance mechanics cleanly from existing `IVisualPresentationAdapter` / `HeadlessPresentationMockAdapter` through Stage 1 (Text Headless) $\to$ Stage 2 (Audio-Visual HUD) $\to$ Stage 3 (2.5D Isometric Regions) $\to$ Stage 4 (Stylized 3D World) without rewriting `SimCore` rules.
2. **Unidirectional Snapshot Boundary (`ADV-DEC-002`)**: Extend `IVisualPresentationAdapter` via [presentation_adapter_contract_skeleton.gd](templates/presentation_adapter_contract_skeleton.gd) so renderers preserve `on_*` EventBus callbacks while consuming read-only `WorldSnapshotDelta` views and submitting validated `ActionIntent` packets.
3. **Hybrid Render Bridge Failover**: Wrap external shared-ring backends behind `bridge_abi_version` + CRC32 checks; on mismatch or heartbeat timeout, bypass back to the native Godot fallback adapter within 1 tick without losing match state.
4. **Same-Seed Oracle Parity (`ADV-SIM-002`)**: Freeze Stage 1 headless `world_state_hash` trajectories every 100 logic ticks and fail CI on any cross-tier divergence or per-frame heap allocation (`ADV-PRF-002`).

---

## 2. Dual-Mode Canary Switches, Chronicles & `.kmod` Sandboxes (`ADV-CAN-001` / `ADV-MOD-001`)

| Pillar | Mandatory Contract | Blocked Anti-Patterns |
| :--- | :--- | :--- |
| **Dual-Mode Canary Gate (`ADV-CAN-001`)** | Layer `FeatureCapabilityRouter` on top of existing `RuntimeModeGate` (`Inv-SV-8`); fall back to `LockedStableProfile` on timeout, schema mismatch, or error spike | Bypassing `RuntimeModeGate`; crashing offline clients on malformed remote JSON |
| **Singleplayer Save Envelope** | Write SHA-256 verified `epoch_<old>.bak` shadow backups alongside `save_migration_engine` and run dry-run validation before migrating local saves | In-place mutation of singleplayer archives across incompatible versions |
| **Chronicle DLC Extraction (`ADV-SIM-002`)** | Consume `ChronicleLoggerPipeline.ChronicleEntryDTO` streams (Dramatic node sampling $\to$ PII/chat scrubbing $\to$ `GameConfig` pack compile $\to$ Stage 1 headless auto-clear) | Retaining player account IDs, IP addresses, or raw chat strings; shipping unwinnable scripts |
| **`.kmod` Sandbox & Attribution (`ADV-MOD-001`)** | Enforce declarative zero-script manifests (`GameConfig` deltas + whitelisted localization + budgeted shaders) with public-key signatures | Executable hooks in multiplayer `.kmod`, `../` traversal, empty-match playtime farming |

---

## 3. Verification & JIT Assets

```bash
python WebGames/scripts/py/audit_docs.py && python WebGames/scripts/py/audit_arch_static.py
pwsh -File WebGames/scripts/ps1/check-gdscript.ps1 && pwsh -File WebGames/scripts/ps1/test-run.ps1 && pwsh -File WebGames/scripts/ps1/audit-all.ps1
```

- [progressive-adapters-and-canary-ops.md](references/progressive-adapters-and-canary-ops.md): Detailed 4-stage adapter matrix, zero-copy SoA ring layout, chronicle scrubber filters, and negative fault-injection criteria.
- [presentation_adapter_contract_skeleton.gd](templates/presentation_adapter_contract_skeleton.gd): Base GDScript contract enforcing `ADV-DEC-002`, zero-alloc delta consumption, and `ADV-CAN-001` fail-closed downgrade hooks.
- [演进 05 索引](../../../WebGames/docs/路线图/02_长期演进区/演进_05_四阶渐进表现适配与可插拔混合渲染桥架构/阶段4_同种子跨表现对拍与双Tick性能验收矩阵.md) / [演进 06 索引](../../../WebGames/docs/路线图/02_长期演进区/演进_06_双模灰度运营编年史萃取与创作者收编闭环/阶段4_单联双模灰度熔断与编年史全链路验收矩阵.md): Full acceptance matrices for roadmap execution.
