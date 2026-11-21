# ==============================================================================
# Module: Progressive Presentation Adapter Base (Extends IVisualPresentationAdapter)
# File Path: .agents/skills/webgames-evolution-and-canary-ops/templates/presentation_adapter_contract_skeleton.gd
# Architecture Role: Unidirectional read-only visual adapter contract (ADV-DEC-002)
# Dependencies & Triggers: Extends IVisualPresentationAdapter; SimCore -> consume_snapshot_delta() -> render_frame()
# Responsibilities: Preserve EventBus callbacks while adding pre-allocated slot buffers (ADV-PRF-002) and canary downgrade
# Exit Semantics & Design Rationale: Fail-closed fallback on ABI or snapshot contract mismatch (ADV-CAN-001)
# ==============================================================================
class_name ProgressiveVisualAdapterContract
extends IVisualPresentationAdapter

## Emitted only when an external or experimental presentation backend degrades to stable baseline.
signal adapter_downgraded(reason_code: String)

var _attached: bool = false
var _degraded: bool = false
var _slot_capacity: int = 0
var _position_x: PackedFloat32Array = PackedFloat32Array()
var _position_y: PackedFloat32Array = PackedFloat32Array()

## Attach adapter buffers once at boot; forbid unbounded per-frame heap growth.
func attach_world(slot_capacity: int) -> void:
    _slot_capacity = maxi(slot_capacity, 0)
    _position_x.resize(_slot_capacity)
    _position_y.resize(_slot_capacity)
    _degraded = false
    _attached = true

## Consume immutable incremental snapshot slice without mutating authoritative SimCore state.
func consume_snapshot_delta(slot_count: int, expected_seed_hash: int, actual_seed_hash: int) -> bool:
    if not _attached:
        return false
    if expected_seed_hash != actual_seed_hash or slot_count > _slot_capacity:
        _trigger_fail_closed_downgrade("SNAPSHOT_ORACLE_MISMATCH")
        return false
    return true

## Interpolate visual state at render tick; subclasses override rendering hooks only.
func render_frame(_alpha_interp: float) -> void:
    pass

## Symmetrically release allocated ring buffers and flags on detach.
func detach_world() -> void:
    _attached = false
    _degraded = false
    _slot_capacity = 0
    _position_x.resize(0)
    _position_y.resize(0)

func is_degraded() -> bool:
    return _degraded

func _trigger_fail_closed_downgrade(reason_code: String) -> void:
    if _degraded:
        return
    _degraded = true
    adapter_downgraded.emit(reason_code)
