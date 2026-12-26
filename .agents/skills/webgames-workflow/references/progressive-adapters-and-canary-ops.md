# Progressive Visual Adapters, Hybrid Bridges & Dual-Mode Canary Governance

Deep reference for `ADV-DEC-002`, `ADV-SIM-002`, `ADV-CAN-001`, and `ADV-MOD-001` aligned with existing `WebGames/` foundations (`IVisualPresentationAdapter`, `RuntimeModeGate`, and `ChronicleLoggerPipeline`).

---

## 1. Four-Tier Visual Presentation Stack (`ADV-DEC-002` / `ADV-SIM-002`)

Every progressive tier extends or wraps `WebGames/backend/infrastructure/event_bus/i_visual_presentation_adapter.gd` without mutating `SimCore` authority or breaking existing `HeadlessPresentationMockAdapter` callers:

| Tier | Primary Medium | Validation Focus | Mandatory Parity Check |
| :--- | :--- | :--- | :--- |
| **Stage 1 (Headless Text)** | Event log stream / structural replay | World causality, economy & ecological loops, AI heuristics | Generates baseline golden `world_state_hash` (`ADV-SIM-002`) |
| **Stage 2 (Audio-Visual HUD)** | Vector icons, causal links, spatial audio cues via `HudEventBridge` | Information hierarchy, locale switching, cue legibility | Zero tick drift against Stage 1 golden trace |
| **Stage 3 (2.5D Isometric Regions)** | `MultiMesh` region terrain slices & element burst particles | Multi-region state transitions & `VisualCueDTO` feedback | Pre-allocated slot buffers only (`ADV-PRF-002`) |
| **Stage 4 (Stylized 3D / Hybrid)** | Chunked LOD meshes, dual-focus camera, optional external bridge | Seamless region-overview to local-focus transition & visual richness | Automatic 1-frame downgrade to built-in renderer on bridge fault |

---

## 2. Fail-Closed Canary Routing & Chronicle Scrubber (`ADV-CAN-001`)

### 2.1 Dual-Mode Stability Matrix (Layered over `RuntimeModeGate`)
- **Singleplayer Stable Track (`Mode.SINGLE_PLAYER`)**: Reuses `RuntimeModeGate.is_single_player()` and `save_migration_engine`; writes SHA-256 `epoch_<old>.bak` shadow snapshots before applying any DLC or version migration.
- **Multiplayer Canary Track (`Mode.ONLINE`)**: Evaluates experimental rulesets only within explicit cohort percentages; reverts to `LockedStableProfile` immediately upon checksum mismatch or remote timeout.

### 2.2 Downstream `ChronicleLoggerPipeline` Sanitization Checklist
1. Consume immutable `ChronicleLoggerPipeline.ChronicleEntryDTO` records and drop all user identifiers (`account_id`, handles, IPs) and unparsed chat buffers before serialization (`ADV-SIM-002`).
2. Score dramatic tension using regional faction reversals and resource-node disruptions, discarding AFK/disconnected matches (`ADV-CAN-001`).
3. Compile anonymized scripts exclusively as standard `GameConfig` tables and require 3 consecutive headless Stage 1 AI clears before publishing to offline DLC catalogs.

---

## 3. Declarative `.kmod` Sandbox Guardrails (`ADV-MOD-001`)

When creators opt in to share `.kmod` packages with multiplayer custom rooms or official curation pipelines:
- Reject any package containing inline scripts, dynamic code loading, unvalidated filesystem escapes (`../`), or unbudgeted shader loops.
- Require cryptographic creator fingerprint headers and upstream derivation attribution.
- Exclude zero-interaction empty custom rooms from creator attribution counters so reward loops stay tamper-resistant.
