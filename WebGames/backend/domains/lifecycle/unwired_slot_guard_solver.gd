# ==============================================================================
# 模块归属: 业务领域层 (Domains · 通用业务集群 (General Domain))
# 文件路径: res://backend/domains/lifecycle/unwired_slot_guard_solver.gd
# 架构定位: Stateless Domain Solver
# 依赖与触发: 纯算法无状态求解器，零跨域依赖
# 职责说明: 校验插槽数据有效性并拦截未接线空槽，杜绝默认值静默伪造绑定
# 退出语义与设计依据: 业务域第一性原理 / 零静默默认值绑定契约
# ==============================================================================

## UnwiredSlotGuardSolver：Stateless Domain Solver
class_name UnwiredSlotGuardSolver
extends RefCounted

const SENTINEL_CONFIG_TABLE: String = "infrastructure.lifecycle"
const SENTINEL_CONFIG_PATH: String = "shutdown_hooks/unwired_slot_sentinel"

## 从 lifecycle 配置读取未接线槽位哨兵字符串
static func _get_unbound_sentinel() -> String:
	return GameConfig.get_string(SENTINEL_CONFIG_TABLE, SENTINEL_CONFIG_PATH, "")

## 校验生命周期插槽完整性与未接线状态
static func validate_slots(payload: Dictionary, required_slots: Array[String]) -> Dictionary:
	var sentinel: String = _get_unbound_sentinel()
	if sentinel.is_empty():
		return {"valid": false, "error_code": "INVALID_UNBOUND_SENTINEL_CONFIG", "unwired_slot": "UNBOUND_SENTINEL"}
	for slot_key in required_slots:
		var raw_slot_entry: Variant = payload.get(slot_key, null)
		if raw_slot_entry == null or (raw_slot_entry is String and (raw_slot_entry.is_empty() or raw_slot_entry == sentinel)):
			return {
				"valid": false,
				"error_code": "UNBOUND_" + slot_key.to_upper(),
				"unwired_slot": slot_key
			}
	return {"valid": true, "error_code": "", "unwired_slot": ""}

## 扫描检测上下文中所有未接线的悬空插槽
static func detect_unwired_slots(payload: Dictionary, candidate_slots: Array[String]) -> Array[String]:
	var unwired_slots: Array[String] = []
	var sentinel: String = _get_unbound_sentinel()
	if sentinel.is_empty():
		return candidate_slots.duplicate()
	for slot_key in candidate_slots:
		var raw_slot_entry: Variant = payload.get(slot_key, null)
		if raw_slot_entry == null:
			unwired_slots.append(slot_key)
		elif raw_slot_entry is String and (String(raw_slot_entry).is_empty() or String(raw_slot_entry) == sentinel):
			unwired_slots.append(slot_key)
	return unwired_slots
